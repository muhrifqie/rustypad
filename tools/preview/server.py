"""Shows the real RustyPad dev window in a local web page and passes clicks and keys on to it.

Development only: `python tools/preview/server.py`, then http://localhost:4791. Needs Pillow and a debug build. The
program runs from a copy, so `cargo build` is never blocked, with a data folder and sample files of its own.
"""

import atexit, ctypes, io, json, os, shutil, subprocess, threading, time, zlib
from ctypes import wintypes as w
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from PIL import Image

PORT = 4791
ROOT = Path(__file__).resolve().parents[2]
BUILT = ROOT / "target/debug/rustypad.exe"
WORK = ROOT / "target/preview"
HOSTS = {f"localhost:{PORT}", f"127.0.0.1:{PORT}"}

u, g, k = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32"), ctypes.WinDLL("kernel32")
u.SetProcessDpiAwarenessContext.argtypes = [w.HANDLE]
u.SetProcessDpiAwarenessContext(w.HANDLE(-4))
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
u.GetWindowDC.argtypes, u.GetWindowDC.restype = [w.HWND], w.HDC
u.ReleaseDC.argtypes = [w.HWND, w.HDC]
u.SetWindowPos.argtypes = [w.HWND, w.HWND] + [ctypes.c_int] * 4 + [w.UINT]
g.CreateCompatibleDC.argtypes, g.CreateCompatibleDC.restype = [w.HDC], w.HDC
g.CreateCompatibleBitmap.argtypes, g.CreateCompatibleBitmap.restype = [w.HDC, ctypes.c_int, ctypes.c_int], w.HBITMAP
g.SelectObject.argtypes, g.SelectObject.restype = [w.HDC, w.HGDIOBJ], w.HGDIOBJ
g.DeleteObject.argtypes, g.DeleteDC.argtypes = [w.HGDIOBJ], [w.HDC]
g.GetDIBits.argtypes = [w.HDC, w.HBITMAP, w.UINT, w.UINT, ctypes.c_void_p, ctypes.c_void_p, w.UINT]

k.CreateJobObjectW.restype = w.HANDLE
k.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]
k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]

# Windows ends the program with this server, however the server ends
job = k.CreateJobObjectW(None, None)
limits = ctypes.create_string_buffer(144)
limits[16:20] = (0x2000).to_bytes(4, "little")  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
k.SetInformationJobObject(job, 9, limits, 144)

lock = threading.Lock()
proc = None
hwnd = None


def start():
    global proc, hwnd
    stop()
    WORK.mkdir(parents=True, exist_ok=True)
    exe = WORK / "rustypad.exe"
    shutil.copy2(BUILT, exe)
    samples = []
    for name in ("catatan.txt", "belanja.txt", "GSUITE X GOPAY.txt", "new 1.txt", "new 2.txt", "new 3.txt"):
        f = WORK / name
        if not f.exists():
            f.write_text("".join(f"{name}: baris contoh {i}\n" for i in range(1, 61)), encoding="utf-8", newline="\r\n")
        samples.append(str(f))
    proc = subprocess.Popen([str(exe), *samples], env={**os.environ, "RUSTYPAD_CONFIG_DIR": str(WORK / "config"), "RUSTYPAD_BACKGROUND": "1"})
    k.AssignProcessToJobObject(job, int(proc._handle))
    hwnd = None
    for _ in range(100):
        hwnd = find_window(proc.pid)
        if hwnd:
            # behind everything; told it is active, so it draws its caret, without taking the real keyboard
            u.SetWindowPos(hwnd, w.HWND(1), 0, 0, 0, 0, 0x1 | 0x2 | 0x10)
            u.PostMessageW(hwnd, 0x6, 1, 0)
            return
        time.sleep(0.1)


def stop():
    if proc and proc.poll() is None:
        proc.terminate()
        proc.wait(5)


def find_window(pid):
    found = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(h, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(w.HWND(h), ctypes.byref(owner))
        if owner.value == pid and u.IsWindowVisible(w.HWND(h)) and u.GetWindowTextLengthW(w.HWND(h)):
            found.append(h)
        return True

    u.EnumWindows(each, 0)
    return found[0] if found else None


def alive():
    return proc is not None and proc.poll() is None and hwnd


def frame():
    """The window's client area, drawn by the window itself (it may lie behind others)."""
    r, c, origin = w.RECT(), w.RECT(), w.POINT()
    u.GetWindowRect(w.HWND(hwnd), ctypes.byref(r))
    u.GetClientRect(w.HWND(hwnd), ctypes.byref(c))
    u.ClientToScreen(w.HWND(hwnd), ctypes.byref(origin))
    width, height = r.right - r.left, r.bottom - r.top
    dc = u.GetWindowDC(hwnd)
    mem = g.CreateCompatibleDC(dc)
    bmp = g.CreateCompatibleBitmap(dc, width, height)
    old = g.SelectObject(mem, bmp)
    u.PrintWindow(hwnd, mem, 2)
    g.SelectObject(mem, old)
    head = (ctypes.c_uint32 * 10)(40, width, (-height) & 0xFFFFFFFF, 1 | (32 << 16), 0, 0, 0, 0, 0, 0)
    buf = ctypes.create_string_buffer(width * height * 4)
    g.GetDIBits(mem, bmp, 0, height, buf, head, 0)
    g.DeleteObject(bmp)
    g.DeleteDC(mem)
    u.ReleaseDC(hwnd, dc)
    image = Image.frombuffer("RGB", (width, height), buf, "raw", "BGRX", 0, 1)
    x, y = origin.x - r.left, origin.y - r.top
    return image.crop((x, y, x + c.right, y + c.bottom))


BUTTONS = {0: (0x201, 0x202, 1), 1: (0x207, 0x208, 0x10), 2: (0x204, 0x205, 2)}
EXTENDED = {0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E}


def point(x, y):
    return ((int(y) & 0xFFFF) << 16) | (int(x) & 0xFFFF)


def key(vk, mods):
    """A key with its modifiers. The program asks Windows which modifiers are down, so they are set for its thread only
    while it handles this one key."""
    scan = 1 | (u.MapVirtualKeyW(vk, 0) << 16) | ((1 << 24) if vk in EXTENDED else 0)
    alt = "alt" in mods and "ctrl" not in mods
    target, me = u.GetWindowThreadProcessId(w.HWND(hwnd), None), k.GetCurrentThreadId()
    u.AttachThreadInput(me, target, True)
    try:
        before, state = (ctypes.c_ubyte * 256)(), (ctypes.c_ubyte * 256)()
        u.GetKeyboardState(before)
        for name, code in (("shift", 0x10), ("ctrl", 0x11), ("alt", 0x12)):
            state[code] = 0x80 if name in mods else 0
        u.SetKeyboardState(state)
        # posted, not sent: shortcuts are looked up in the program's message loop
        u.PostMessageW(hwnd, 0x104 if alt else 0x100, vk, scan | ((1 << 29) if alt else 0))
        u.PostMessageW(hwnd, 0x105 if alt else 0x101, vk, scan | (3 << 30) | ((1 << 29) if alt else 0))
        time.sleep(0.04)
        u.SetKeyboardState(before)
    finally:
        u.AttachThreadInput(me, target, False)


def handle(e):
    kind = e["t"]
    if kind == "restart":
        return start()
    if not alive():
        return
    if kind in ("down", "up", "move"):
        down, up, flag = BUTTONS.get(e.get("b", 0), BUTTONS[0])
        held = {1: 1, 2: 2, 4: 0x10}.get(e.get("held", 0), 0)
        at = point(e["x"], e["y"])
        if kind != "up":
            u.PostMessageW(hwnd, 0x200, held if kind == "move" else 0, at)
        if kind == "down":
            u.PostMessageW(hwnd, down, flag, at)
        elif kind == "up":
            u.PostMessageW(hwnd, up, 0, at)
    elif kind == "wheel":
        p = w.POINT(int(e["x"]), int(e["y"]))
        u.ClientToScreen(w.HWND(hwnd), ctypes.byref(p))
        u.PostMessageW(hwnd, 0x20A, (int(e["d"]) & 0xFFFF) << 16, point(p.x, p.y))
    elif kind == "text":
        for unit in memoryview(e["s"].encode("utf-16-le")).cast("H"):
            u.PostMessageW(hwnd, 0x102, unit, 1)
    elif kind == "key":
        key(int(e["vk"]), e["mods"])
    elif kind == "size":
        r, c = w.RECT(), w.RECT()
        u.GetWindowRect(w.HWND(hwnd), ctypes.byref(r))
        u.GetClientRect(w.HWND(hwnd), ctypes.byref(c))
        width = int(e["w"]) + (r.right - r.left) - c.right
        height = int(e["h"]) + (r.bottom - r.top) - c.bottom
        # no move, no z-order, no activation
        u.SetWindowPos(hwnd, None, 0, 0, width, height, 0x2 | 0x4 | 0x10)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, code, body=b"", kind="text/plain", **headers):
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        for name, value in headers.items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.headers.get("Host") not in HOSTS:
            return self.reply(403)
        if self.path == "/":
            return self.reply(200, Path(__file__).with_name("index.html").read_bytes(), "text/html; charset=utf-8")
        if not self.path.startswith("/frame"):
            return self.reply(404)
        seen = self.path.partition("?")[2]
        until = time.time() + 2
        while time.time() < until:
            with lock:
                image = frame() if alive() else None
            if image is None or 0 in image.size:
                return self.reply(503)
            tag = str(zlib.crc32(image.tobytes()))
            if tag != seen:
                out = io.BytesIO()
                image.save(out, "PNG", compress_level=1)
                return self.reply(200, out.getvalue(), "image/png", Tag=tag)
            time.sleep(0.03)
        self.reply(204)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        # other web pages can't send this header without being allowed to, and nobody is
        if self.headers.get("Host") not in HOSTS or self.headers.get("X-Preview") != "1":
            return self.reply(403)
        with lock:
            for e in json.loads(body):
                handle(e)
        self.reply(204)


if __name__ == "__main__":
    atexit.register(stop)
    start()
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
