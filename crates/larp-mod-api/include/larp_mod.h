/* The ABI between larp and mods, for C and C++ (the Rust crate larp-mod-api describes the same).
 *
 * A mod is a DLL in the folder LARP_MODS names, exporting
 *
 *     __declspec(dllexport) void larp_mod_main(const LarpModApi* api);
 *
 * called once before the title starts (and again after each hot reload). Register tick callbacks and commands
 * there; natives may be invoked only from a tick or command callback, which run on the title's game thread once a
 * frame after its scripts ran. Arguments are 64-bit slots: ints, floats, bools, strings and pointers one each,
 * entities (LarpGuid) and vectors (LarpVector3) two each; four slots come back.
 *
 * Functions that act for "the mod" (on_tick, on_command, capture_input, data_dir, ...) know it by the callback
 * running: call them from larp_mod_main or a callback, not from a thread of the mod's own. A mod that starts
 * threads stops them in an on_unload callback: its DLL is unloaded on hot reload.
 *
 * Version 1 had the fields up to tick_count; later versions only add at the end. Check api->version. */
#ifndef LARP_MOD_H
#define LARP_MOD_H

#include <stdbool.h>
#include <stdint.h>

#define LARP_MOD_API_VERSION 3

typedef void (*LarpTickFn)(void* user);
typedef void (*LarpCommandFn)(const char* args, void* user);
/* Asked before each script start (name hash = joaat of the lowercased
   name); false refuses it. Game thread, inside the script update: no
   natives here. */
typedef bool (*LarpScriptStartFn)(uint32_t name_hash, void* user);

/* A span of text: column on the panel's grid, and a tone (0 text, 1 heading, 2 dim, 3 value, 4 good, 5 warn,
 * 6 accent, 7 the colour in rgb). */
typedef struct LarpSpan {
    const char* text;
    uint16_t column;
    uint8_t tone;
    uint8_t rgb[3];
} LarpSpan;

/* A row: band 0 plain, 1 title, 2 selected, 3 rule, 4 head (twice the size), 5 meter (a bar `thick` pixels high,
 * filled value/65535 of the way in rgb). */
typedef struct LarpRow {
    const LarpSpan* spans;
    uint32_t span_count;
    uint8_t band;
    uint8_t rgb[3];
    uint16_t value;
    uint8_t thick;
    uint8_t reserved;
} LarpRow;

enum { LARP_SURFACE_MENU = 0, LARP_SURFACE_HUD = 1 };

/* The host's first pad: XInput-style buttons, triggers 0..1, sticks -1..1 (up positive). */
typedef struct LarpPad {
    uint32_t connected;
    uint32_t buttons;
    float left_trigger, right_trigger, left_x, left_y, right_x, right_y;
} LarpPad;

enum {
    LARP_PAD_MENU = 0x1, LARP_PAD_VIEW = 0x2, LARP_PAD_A = 0x4, LARP_PAD_B = 0x8, LARP_PAD_X = 0x10, LARP_PAD_Y = 0x20,
    LARP_PAD_UP = 0x40, LARP_PAD_DOWN = 0x80, LARP_PAD_LEFT = 0x100, LARP_PAD_RIGHT = 0x200,
    LARP_PAD_LB = 0x400, LARP_PAD_RB = 0x800, LARP_PAD_LS = 0x1000, LARP_PAD_RS = 0x2000,
};

typedef struct LarpModApi {
    uint32_t size;
    uint32_t version;
    /* Version 1. */
    void (*log)(const char* module, const char* text);
    void (*on_tick)(LarpTickFn tick, void* user);
    bool (*invoke)(uint64_t hash, const uint64_t* args, uint32_t count, uint64_t* result /* [4] or NULL */);
    bool (*key_pressed)(uint32_t virtual_key); /* went down since the last tick */
    bool (*key_down)(uint32_t virtual_key);
    bool (*native_exists)(uint64_t hash);
    uint64_t (*tick_count)(void);
    /* Version 2. */
    void (*on_command)(const char* name, LarpCommandFn command, void* user); /* control file: mod <name> <args> */
    void (*reply)(const char* text);                                         /* a line of the command's answer */
    bool (*show_panel)(uint32_t surface, uint16_t columns, const LarpRow* rows, uint32_t row_count);
    void (*hide_panel)(uint32_t surface);
    void (*notify)(const char* text, uint32_t ms);
    void (*capture_input)(bool on); /* the title gets no input while on */
    bool (*pad)(LarpPad* out);
    bool (*pad_pressed)(uint32_t buttons);
    const char* (*data_dir)(void);
    void (*on_unload)(LarpTickFn unload, void* user);
    double (*seconds)(void);
    /* Version 3. */
    void (*on_script_start)(LarpScriptStartFn filter, void* user);
    void (*bare_content)(bool on);
} LarpModApi;

typedef struct LarpGuid { _Alignas(16) uint64_t low; uint64_t high; } LarpGuid;
typedef struct LarpVector3 { _Alignas(16) float x, y, z, pad; } LarpVector3;

#endif
