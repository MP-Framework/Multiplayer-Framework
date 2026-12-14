// SDK boundary only. No hooks, effect interfaces or driver property writes.
// Created, read and released exclusively on the reader worker.
#define WIN32_LEAN_AND_MEAN
#ifndef WINVER
#define WINVER 0x0602
#endif
#define DIRECTINPUT_VERSION 0x0800
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <cfgmgr32.h>
#include <dinput.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    GUID id;
    DWORD product;
    WCHAR name[128];
} Entry;

typedef struct {
    DWORD axes, hats, buttons;
    DWORD codes[352];
    LONG low[64], high[64];
} Layout;

typedef struct {
    LONG axes[64];
    DWORD hats[32];
    BYTE buttons[256];
} Reading;

C_ASSERT(sizeof(Entry) == 276);
C_ASSERT(sizeof(Layout) == 1932);
C_ASSERT(sizeof(Reading) == 640);

typedef struct {
    HCMNOTIFICATION notification;
    volatile LONG changed;
    HMODULE module;
    IDirectInput8W *api;
} Context;

typedef HRESULT (WINAPI *CreateInput)(HINSTANCE,DWORD,REFIID,LPVOID*,LPUNKNOWN);

Context *sixm_di_start(void) {
    HMODULE owner = NULL;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
            GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            (LPCWSTR)&sixm_di_start, &owner)) return NULL;
    Context *ctx = calloc(1, sizeof(*ctx));
    if (!ctx) return NULL;
    if (FAILED(CoInitializeEx(NULL, COINIT_MULTITHREADED))) {
        free(ctx);
        return NULL;
    }
    ctx->module = LoadLibraryExW(L"dinput8.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (ctx->module) {
        CreateInput create = (CreateInput)GetProcAddress(ctx->module, "DirectInput8Create");
        if (create && SUCCEEDED(create(owner, DIRECTINPUT_VERSION,
                &IID_IDirectInput8W, (void**)&ctx->api, NULL))) return ctx;
        FreeLibrary(ctx->module);
    }
    CoUninitialize();
    free(ctx);
    return NULL;
}

// Notification payloads, including paths, never enter application state.
static DWORD CALLBACK changed(HCMNOTIFICATION registration, void *context,
        CM_NOTIFY_ACTION action, PCM_NOTIFY_EVENT_DATA event, DWORD bytes) {
    (void)registration; (void)action; (void)event; (void)bytes;
    InterlockedExchange(&((Context*)context)->changed, 1);
    return ERROR_SUCCESS;
}

int sixm_di_notice(Context *ctx) {
    if (!ctx->notification) {
        // GUID_DEVINTERFACE_HID (Windows SDK hidclass.h).
        static const GUID hid = {0x4d1e55b2,0xf16f,0x11cf,{0x88,0xcb,0,0x11,0x11,0,0,0x30}};
        CM_NOTIFY_FILTER filter = {0};
        filter.cbSize = sizeof(filter);
        filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
        filter.u.DeviceInterface.ClassGuid = hid;
        HCMNOTIFICATION handle = NULL;
        if (CM_Register_Notification(&filter,ctx,changed,&handle) != CR_SUCCESS) return -1;
        ctx->notification = handle;
        return 1;
    }
    return InterlockedExchange(&ctx->changed, 0);
}

void sixm_di_finish(Context *ctx) {
    // Never detach a live DLL callback. Only the scanner owns a registration.
    if (ctx->notification) {
        while (CM_Unregister_Notification(ctx->notification) != CR_SUCCESS) Sleep(100);
    }
    IDirectInput8_Release(ctx->api);
    FreeLibrary(ctx->module);
    CoUninitialize();
    free(ctx);
}

typedef struct {
    Entry *items;
    DWORD count, capacity;
} Scan;

static BOOL CALLBACK collect(const DIDEVICEINSTANCEW *info, void *user) {
    if (GET_DIDEVICE_TYPE(info->dwDevType) == DI8DEVTYPE_KEYBOARD ||
        GET_DIDEVICE_TYPE(info->dwDevType) == DI8DEVTYPE_MOUSE) return DIENUM_CONTINUE;
    Scan *scan = user;
    if (scan->count >= scan->capacity) {
        ++scan->count; // signal incomplete identity set; retry with more room
        return DIENUM_STOP;
    }
    Entry *item = &scan->items[scan->count++];
    item->id = info->guidInstance;
    // Only the PIDVID product GUID convention contains product codes.
    item->product = memcmp(info->guidProduct.Data4 + 2, "PIDVID", 6) == 0
        ? info->guidProduct.Data1 : 0;
    memcpy(item->name, info->tszProductName, sizeof(item->name));
    item->name[127] = 0;
    return DIENUM_CONTINUE;
}

int sixm_di_scan(Context *ctx, Entry *out, DWORD capacity) {
    Scan s = {out, 0, capacity};
    HRESULT hr = IDirectInput8_EnumDevices(ctx->api, DI8DEVCLASS_GAMECTRL,
                                          collect, &s, DIEDFL_ATTACHEDONLY);
    return FAILED(hr) ? -1 : (int)s.count;
}

typedef struct {
    DWORD codes[352];
    DWORD count;
} Objects;

static BOOL CALLBACK object(const DIDEVICEOBJECTINSTANCEW *o, void *user) {
    Objects *objects = user;
    DWORD kind = DIDFT_GETTYPE(o->dwType);
    if (kind != DIDFT_ABSAXIS && kind != DIDFT_POV && !(kind & DIDFT_BUTTON))
        return DIENUM_CONTINUE;
    if (objects->count >= 352) {
        ++objects->count;
        return DIENUM_STOP;
    }
    objects->codes[objects->count++] = o->dwType & 0x00FFFFFF;
    return DIENUM_CONTINUE;
}

static int order(const void *a, const void *b) {
    DWORD x = *(const DWORD*)a, y = *(const DWORD*)b;
    return (x > y) - (x < y);
}

static BOOL configure(IDirectInputDevice8W *dev, Layout *layout) {
    Objects objects = {0};
    if (FAILED(IDirectInputDevice8_EnumObjects(dev, object, &objects,
            DIDFT_ABSAXIS | DIDFT_BUTTON | DIDFT_POV)) ||
        !objects.count || objects.count > 352) return FALSE;

    // Build an explicit offset map from stable object types and instances,
    // never from driver enumeration order or guessed pedal positions.
    qsort(objects.codes, objects.count, sizeof(DWORD), order);
    DIOBJECTDATAFORMAT fields[352] = {0};
    for (DWORD i = 0; i < objects.count; ++i) {
        DWORD code = objects.codes[i], kind = DIDFT_GETTYPE(code);
        if (i && code == objects.codes[i - 1]) return FALSE;
        fields[i].dwType = layout->codes[i] = code;
        if (kind == DIDFT_ABSAXIS) {
            if (layout->axes >= 64) return FALSE;
            fields[i].dwOfs = (DWORD)offsetof(Reading, axes) + 4 * layout->axes++;
        } else if (kind == DIDFT_POV) {
            if (layout->hats >= 32) return FALSE;
            fields[i].dwOfs = (DWORD)offsetof(Reading, hats) + 4 * layout->hats++;
        } else {
            if (layout->buttons >= 256) return FALSE;
            fields[i].dwOfs = (DWORD)offsetof(Reading, buttons) + layout->buttons++;
        }
    }
    DIDATAFORMAT format = {sizeof(DIDATAFORMAT), sizeof(DIOBJECTDATAFORMAT),
                           DIDF_ABSAXIS, sizeof(Reading), objects.count, fields};
    if (FAILED(IDirectInputDevice8_SetDataFormat(dev, &format))) return FALSE;
    for (DWORD n = 0; n < layout->axes; ++n) {
        DIPROPRANGE limits = {0};
        limits.diph.dwSize = sizeof(limits);
        limits.diph.dwHeaderSize = sizeof(limits.diph);
        limits.diph.dwHow = DIPH_BYOFFSET;
        limits.diph.dwObj = n * 4;
        if (FAILED(IDirectInputDevice8_GetProperty(dev, DIPROP_RANGE, &limits.diph))
            || limits.lMin == DIPROPRANGE_NOMIN || limits.lMax == DIPROPRANGE_NOMAX
            || limits.lMin >= limits.lMax) continue; // zero pair: omit this axis
        layout->low[n] = limits.lMin;
        layout->high[n] = limits.lMax;
    }
    return TRUE;
}

static BOOL focused(HWND window) {
    DWORD owner = 0;
    return window && IsWindow(window) && GetAncestor(window, GA_ROOT) == window &&
        GetForegroundWindow() == window && GetWindowThreadProcessId(window, &owner) &&
        owner == GetCurrentProcessId();
}

IDirectInputDevice8W *sixm_di_open(Context *ctx, HWND window,
                                  const Entry *item, Layout *layout) {
    IDirectInputDevice8W *dev = NULL;
    if (!focused(window)) return NULL;
    if (FAILED(IDirectInput8_CreateDevice(ctx->api, &item->id, &dev, NULL))) return NULL;
    if (FAILED(IDirectInputDevice8_SetCooperativeLevel(dev, window,
            DISCL_FOREGROUND | DISCL_NONEXCLUSIVE)) ||
            !configure(dev, layout) || !focused(window) || FAILED(IDirectInputDevice8_Acquire(dev))) {
        IDirectInputDevice8_Release(dev);
        return NULL;
    }
    return dev;
}

// Only the driving reader, once per observed connection while logging.
typedef struct {
    HRESULT caps_hr, center_hr;
    DWORD flags, type, period, resolution, driver, firmware, center;
    HRESULT object_hr[64];
    DWORD actuator[64];
} Facts;
C_ASSERT(sizeof(Facts) == 548);

void sixm_di_facts(IDirectInputDevice8W *dev, DWORD axes, Facts *out) {
    DIDEVCAPS caps = {0};
    caps.dwSize = sizeof(caps);
    out->caps_hr = IDirectInputDevice8_GetCapabilities(dev, &caps);
    if (SUCCEEDED(out->caps_hr)) {
        out->flags = caps.dwFlags;
        out->type = caps.dwDevType;
        out->period = caps.dwFFSamplePeriod;
        out->resolution = caps.dwFFMinTimeResolution;
        out->driver = caps.dwFFDriverVersion;
        out->firmware = caps.dwFirmwareRevision;
    }
    DIPROPDWORD center = {0};
    center.diph.dwSize = sizeof(center);
    center.diph.dwHeaderSize = sizeof(center.diph);
    center.diph.dwHow = DIPH_DEVICE;
    out->center_hr = IDirectInputDevice8_GetProperty(dev, DIPROP_AUTOCENTER, &center.diph);
    if (SUCCEEDED(out->center_hr)) out->center = center.dwData;
    for (DWORD n = 0; n < axes && n < 64; ++n) {
        DIDEVICEOBJECTINSTANCEW object = {0};
        object.dwSize = sizeof(object);
        out->object_hr[n] = IDirectInputDevice8_GetObjectInfo(dev, &object, n * 4, DIPH_BYOFFSET);
        if (SUCCEEDED(out->object_hr[n]))
            out->actuator[n] = (object.dwFlags & DIDOI_FFACTUATOR) != 0;
    }
}

int sixm_di_read(IDirectInputDevice8W *dev, Reading *out) {
    if (FAILED(IDirectInputDevice8_Poll(dev))) return 0;
    return SUCCEEDED(IDirectInputDevice8_GetDeviceState(dev, sizeof(*out), out));
}

void sixm_di_close(IDirectInputDevice8W *dev) {
    IDirectInputDevice8_Unacquire(dev);
    IDirectInputDevice8_Release(dev);
}
