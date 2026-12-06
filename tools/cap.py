# Capture a top-level window to PNG using only ctypes + zlib (no PIL / no Add-Type).
import ctypes, ctypes.wintypes as wt, struct, zlib, sys, time

u32 = ctypes.WinDLL("user32", use_last_error=True)
g32 = ctypes.WinDLL("gdi32", use_last_error=True)

class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG),
                ("biPlanes", wt.WORD), ("biBitCount", wt.WORD), ("biCompression", wt.DWORD),
                ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", wt.LONG),
                ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]

class BITMAPINFO(ctypes.Structure):
    _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", wt.DWORD * 3)]

class RECT(ctypes.Structure):
    _fields_ = [("left", wt.LONG), ("top", wt.LONG), ("right", wt.LONG), ("bottom", wt.LONG)]

def png(path, w, h, bgra):
    raw = bytearray()
    stride = w * 4
    for y in range(h):
        raw.append(0)
        row = bgra[y * stride:(y + 1) * stride]
        rgb = bytearray(w * 3)
        rgb[0::3] = row[2::4]
        rgb[1::3] = row[1::4]
        rgb[2::3] = row[0::4]
        raw += rgb
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    out = b"\x89PNG\r\n\x1a\n"
    out += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    out += chunk(b"IDAT", zlib.compress(bytes(raw), 6))
    out += chunk(b"IEND", b"")
    open(path, "wb").write(out)

def grab(title, path, pad=0):
    hwnd = u32.FindWindowW(None, title)
    if not hwnd:
        print("window not found:", title); return 1
    u32.ShowWindow(hwnd, 9)          # SW_RESTORE
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)  # TOPMOST, NOSIZE|NOMOVE|SHOWWINDOW
    u32.SetForegroundWindow(hwnd)
    u32.SetWindowPos(hwnd, -2, 0, 0, 0, 0, 0x0001 | 0x0002)          # NOTOPMOST
    time.sleep(1.0)
    r = RECT()
    u32.GetWindowRect(hwnd, ctypes.byref(r))
    x, y = r.left - pad, r.top - pad
    w, h = (r.right - r.left) + pad * 2, (r.bottom - r.top) + pad * 2
    src = u32.GetDC(0)
    mem = g32.CreateCompatibleDC(src)
    bmp = g32.CreateCompatibleBitmap(src, w, h)
    g32.SelectObject(mem, bmp)
    g32.BitBlt(mem, 0, 0, w, h, src, x, y, 0x00CC0020)  # SRCCOPY (WebView2 不支持 PrintWindow)
    bi = BITMAPINFO()
    bi.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.bmiHeader.biWidth = w
    bi.bmiHeader.biHeight = -h        # top-down
    bi.bmiHeader.biPlanes = 1
    bi.bmiHeader.biBitCount = 32
    bi.bmiHeader.biCompression = 0    # BI_RGB
    buf = ctypes.create_string_buffer(w * h * 4)
    g32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bi), 0)
    png(path, w, h, buf.raw)
    g32.DeleteObject(bmp); g32.DeleteDC(mem); u32.ReleaseDC(0, src)
    print("saved %s %dx%d from (%d,%d)" % (path, w, h, x, y))
    return 0

def grab_screen(path):
    w = u32.GetSystemMetrics(0); h = u32.GetSystemMetrics(1)
    src = u32.GetDC(0)
    mem = g32.CreateCompatibleDC(src)
    bmp = g32.CreateCompatibleBitmap(src, w, h)
    g32.SelectObject(mem, bmp)
    g32.BitBlt(mem, 0, 0, w, h, src, 0, 0, 0x00CC0020)
    bi = BITMAPINFO()
    bi.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = 0
    buf = ctypes.create_string_buffer(w * h * 4)
    g32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bi), 0)
    png(path, w, h, buf.raw)
    g32.DeleteObject(bmp); g32.DeleteDC(mem); u32.ReleaseDC(0, src)
    print("saved full screen %dx%d -> %s" % (w, h, path))
    return 0

if __name__ == "__main__":
    title = sys.argv[1] if len(sys.argv) > 1 else "DeFilter"
    out = sys.argv[2] if len(sys.argv) > 2 else r"E:\de-fillter\target\shots\shot.png"
    if title == "-":
        sys.exit(grab_screen(out))
    sys.exit(grab(title, out))
