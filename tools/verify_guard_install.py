"""Load-only smoke test; never executes game entry points or initializes graphics.
Usage: python tools/verify_guard_install.py <prepared title DLL> <sixm.dll>
The title DLL must be the loader-prepared b99f876b74d4a77f image.
"""
import ctypes
from ctypes import wintypes
from pathlib import Path
import re
import sys
import tempfile

k = ctypes.WinDLL('kernel32', use_last_error=True)
k.LoadLibraryExW.argtypes = [wintypes.LPCWSTR, wintypes.HANDLE, wintypes.DWORD]
k.LoadLibraryExW.restype = wintypes.HMODULE
k.LoadLibraryW.argtypes = [wintypes.LPCWSTR]
k.LoadLibraryW.restype = wintypes.HMODULE
k.GetProcAddress.argtypes = [wintypes.HMODULE, ctypes.c_char_p]
k.GetProcAddress.restype = ctypes.c_void_p

title = Path(sys.argv[1]).resolve()
dll = Path(sys.argv[2]).resolve()
assert title.name == 'larp-image-b99f876b74d4a77f.dll'
# DONT_RESOLVE_DLL_REFERENCES: map code, do not run title entry/TLS callbacks.
base = k.LoadLibraryExW(str(title), None, 1)
if not base:
    raise ctypes.WinError(ctypes.get_last_error())
mod = k.LoadLibraryW(str(dll))
if not mod:
    raise ctypes.WinError(ctypes.get_last_error())
entry = k.GetProcAddress(mod, b'larp_mod_main')
assert entry
api_source = (Path(__file__).resolve().parents[1] / 'crates/larp-mod-api/src/lib.rs').read_text(encoding='utf-8-sig')
body = api_source.split('pub struct Api {', 1)[1].split('\n}', 1)[0]
names = re.findall(r'^\s*pub (\w+):', body, re.MULTILINE)
assert names[:2] == ['size', 'version']

# Every slot is a non-null function pointer. Only registration, logging and
# data_dir are called during entry; no tick/command/native is executed.
Noop = ctypes.CFUNCTYPE(ctypes.c_uint64)
Log = ctypes.CFUNCTYPE(None, ctypes.c_char_p, ctypes.c_char_p)
Registration = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_void_p)
Command = ctypes.CFUNCTYPE(None, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_void_p)
Data = ctypes.CFUNCTYPE(ctypes.c_void_p)
lines = []
callbacks = [Noop(lambda: 0) for _ in names[2:]]
with tempfile.TemporaryDirectory(prefix='sixm-guard-host-') as temp:
    Path(temp, 'no-update.txt').write_text('offline smoke test')
    data = ctypes.create_string_buffer(temp.encode())
    selected = {
        'log': Log(lambda module, text: lines.append(text.decode(errors='replace'))),
        'on_tick': Registration(lambda callback, user: None),
        'on_unload': Registration(lambda callback, user: None),
        'on_command': Command(lambda name, callback, user: None),
        'data_dir': Data(lambda: ctypes.addressof(data)),
    }
    for name, cb in selected.items():
        callbacks[names.index(name) - 2] = cb
    class Api(ctypes.Structure):
        _fields_ = [('size', ctypes.c_uint32), ('version', ctypes.c_uint32)] + [(n, ctypes.c_void_p) for n in names[2:]]
    api = Api(ctypes.sizeof(Api), 4, *[ctypes.cast(cb, ctypes.c_void_p).value for cb in callbacks])
    original_invoke = api.invoke
    ctypes.CFUNCTYPE(None, ctypes.POINTER(Api))(entry)(ctypes.byref(api))
    assert api.invoke == original_invoke, 'the host-owned API table was changed'
    assert 'native task order: native lock -> task registry -> entity' in lines
    for line in lines:
        print(line)
    expected = {
        'vehicle update lookup': 0x35F43BA, 'update allocation': 0x1537542,
        'update record': 0x1537562, 'update array': 0x15373FA,
        'update array scan': 0x153744C,
        'vehicle update boundary': 0x3D012A9,
        'vehicle later consumer': 0x3889977,
        'vehicle motion boundary': 0x3CFED30,
        'vehicle motion consumer': 0x3D03745,
        'vehicle part set': 0x518D3C0,
        'vehicle part physics': 0x51364AE,
        'vehicle collision target': 0x505AC22,
    }
    for label, offset in expected.items():
        assert f'crashfix: {label}: the guard is in' in lines, label
        raw = ctypes.string_at(base + offset, 14)
        assert raw[:6] == b'\xff\x25\0\0\0\0', label
        stub = int.from_bytes(raw[6:], 'little')
        assert stub and ctypes.string_at(stub, 3), label
        print('Verified mapped title guard', label, hex(offset))
print('PASS: release DLL installed all expected guards into the actual prepared title image.')
# Process exit releases the DLLs. Never invoke game code or unload callbacks.
