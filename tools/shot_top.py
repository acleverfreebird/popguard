# DPI-aware window capture: bring window to front, BitBlt at real physical pixels,
# optionally downscale by an integer factor, write PNG (ctypes + zlib only).
import ctypes, ctypes.wintypes as wt, struct, zlib, sys, time

sys.path.insert(0, r"E:\de-fillter\tools")
from cap import png, BITMAPINFO, BITMAPINFOHEADER, RECT  # reuse helpers

u32 = ctypes.WinDLL("user32", use_last_error=True)
g32 = ctypes.WinDLL("gdi32", use_last_error=True)

# 让本进程按物理像素工作，否则 200% 缩放时只能拿到半个窗口
try:
    u32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))  # PER_MONITOR_AWARE_V2
except Exception:
    u32.SetProcessDPIAware()

def grab(hwnd, path, scale=2):
    u32.ShowWindow(hwnd, 9)
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)  # TOPMOST, keep size
    time.sleep(1.2)
    r = RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    src = u32.GetDC(0)
    mem = g32.CreateCompatibleDC(src)
    bmp = g32.CreateCompatibleBitmap(src, w, h)
    g32.SelectObject(mem, bmp)
    g32.BitBlt(mem, 0, 0, w, h, src, r.left, r.top, 0x00CC0020)
    bi = BITMAPINFO()
    bi.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = 0
    buf = ctypes.create_string_buffer(w * h * 4)
    g32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bi), 0)
    raw = buf.raw
    if scale > 1:
        sw, sh = w // scale, h // scale
        out = bytearray(sw * sh * 4)
        for y in range(sh):
            sy = y * scale
            row = raw[sy * w * 4:(sy + 1) * w * 4]
            for x in range(sw):
                si = x * scale * 4
                di = (y * sw + x) * 4
                out[di:di + 4] = row[si:si + 4]
        png(path, sw, sh, bytes(out))
        print("saved %s  %dx%d (1/%d of %dx%d) at (%d,%d)" % (path, sw, sh, scale, w, h, r.left, r.top))
    else:
        png(path, w, h, raw)
        print("saved %s  %dx%d at (%d,%d)" % (path, w, h, r.left, r.top))
    g32.DeleteObject(bmp); g32.DeleteDC(mem); u32.ReleaseDC(0, src)

if __name__ == "__main__":
    title = sys.argv[1]
    out = sys.argv[2]
    scale = int(sys.argv[3]) if len(sys.argv) > 3 else 2
    hwnd = u32.FindWindowW(None, title)
    if not hwnd:
        print("window not found:", title); sys.exit(1)
    grab(hwnd, out, scale)
