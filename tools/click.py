# Click inside the app at image coordinates (1 image px = 1 CSS px) and capture.
import ctypes, ctypes.wintypes as wt, sys, time

sys.path.insert(0, r"E:\de-fillter\tools")
import shot_top  # applies DPI awareness on import

u32 = ctypes.WinDLL("user32", use_last_error=True)

def dpr(hwnd):
    try:
        d = u32.GetDpiForWindow(hwnd)
    except Exception:
        d = 96
    return (d or 96) / 96.0

def click_client(hwnd, css_x, css_y):
    f = dpr(hwnd)
    r = wt.RECT(); u32.GetWindowRect(hwnd, ctypes.byref(r))
    pt = wt.POINT(0, 0); u32.ClientToScreen(hwnd, ctypes.byref(pt))
    title = (pt.y - r.top) / f          # title bar height in CSS px
    cx = int(pt.x + css_x * f)
    cy = int(pt.y + (css_y - title) * f)
    u32.SetCursorPos(cx, cy)
    time.sleep(0.2)
    u32.mouse_event(0x0002, 0, 0, 0, 0)   # LEFTDOWN
    time.sleep(0.08)
    u32.mouse_event(0x0004, 0, 0, 0, 0)   # LEFTUP
    return cx, cy, title

if __name__ == "__main__":
    title, x, y, out = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), sys.argv[4]
    scale = int(sys.argv[5]) if len(sys.argv) > 5 else 2
    hwnd = u32.FindWindowW(None, title)
    if not hwnd:
        print("no window"); sys.exit(1)
    u32.ShowWindow(hwnd, 9)
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)
    u32.SetForegroundWindow(hwnd)
    time.sleep(0.6)
    print("click at", click_client(hwnd, x, y))
    time.sleep(0.9)
    shot_top.grab(hwnd, out, scale)
