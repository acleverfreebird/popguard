# Focus the app window, send Ctrl+<n>, and capture it. DPI aware.
import ctypes, ctypes.wintypes as wt, sys, time

sys.path.insert(0, r"E:\de-fillter\tools")
import shot_top, cap  # noqa: E402  (shot_top applies DPI awareness on import)

u32 = ctypes.WinDLL("user32", use_last_error=True)

VK_CONTROL = 0x11
KEYUP = 0x0002

def focus(hwnd):
    u32.ShowWindow(hwnd, 9)
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)
    fg = u32.GetForegroundWindow()
    if fg != hwnd:
        # 允许本进程抢前台：临时附加到当前前台线程的输入队列
        cur = ctypes.windll.kernel32.GetCurrentThreadId()
        tid = u32.GetWindowThreadProcessId(fg, None)
        u32.AttachThreadInput(cur, tid, True)
        u32.SetForegroundWindow(hwnd)
        u32.AttachThreadInput(cur, tid, False)
    time.sleep(0.6)
    return u32.GetForegroundWindow() == hwnd

def tap(vk):
    u32.keybd_event(vk, 0, 0, 0)
    time.sleep(0.05)
    u32.keybd_event(vk, 0, KEYUP, 0)

def ctrl_key(vk):
    u32.keybd_event(VK_CONTROL, 0, 0, 0)
    time.sleep(0.03)
    tap(vk)
    time.sleep(0.03)
    u32.keybd_event(VK_CONTROL, 0, KEYUP, 0)

if __name__ == "__main__":
    title, vk, out = sys.argv[1], int(sys.argv[2], 16), sys.argv[3]
    scale = int(sys.argv[4]) if len(sys.argv) > 4 else 2
    hwnd = u32.FindWindowW(None, title)
    if not hwnd:
        print("no window"); sys.exit(1)
    print("focused:", focus(hwnd))
    ctrl_key(vk)
    time.sleep(0.8)
    shot_top.grab(hwnd, out, scale)
