# Capture each tab of the already-running PopGuard window at CSS scale.
import ctypes, ctypes.wintypes as wt, sys, time
sys.path.insert(0, r"E:\de-fillter\tools")
import shot_top  # sets DPI awareness on import

u32 = ctypes.WinDLL("user32", use_last_error=True)

VK = {"1": 0x31, "2": 0x32, "3": 0x33, "4": 0x34}

def key_combo(vk):
    u32.keybd_event(0x11, 0, 0, 0)              # Ctrl down
    time.sleep(0.03)
    u32.keybd_event(vk, 0, 0, 0)
    time.sleep(0.03)
    u32.keybd_event(vk, 0, 2, 0)
    u32.keybd_event(0x11, 0, 2, 0)

def main():
    hwnd = u32.FindWindowW(None, "PopGuard")
    if not hwnd:
        print("no window"); return 1
    u32.ShowWindow(hwnd, 9)
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)
    u32.SetForegroundWindow(hwnd)
    time.sleep(0.6)
    for name, n in (("rules", "1"), ("logs", "2"), ("windows", "3"), ("settings", "4")):
        key_combo(VK[n])
        time.sleep(0.9)
        shot_top.grab(hwnd, rf"E:\de-fillter\tools\shots\cur_{name}.png", 2)
    key_combo(VK["1"])
    return 0

sys.exit(main())
