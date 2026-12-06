# Verify pass: launch a fresh DeFilter with an isolated config, capture each tab.
# usage: python cap_verify.py <prefix> <theme> [w h]
import ctypes, ctypes.wintypes as wt, json, os, subprocess, sys, time
sys.path.insert(0, r"E:\de-fillter\tools")
import shot_top  # DPI awareness

u32 = ctypes.WinDLL("user32", use_last_error=True)
EXE = r"E:\de-fillter\target\release\defilter.exe"
OUT = r"E:\de-fillter\tools\shots"
VK = {"1": 0x31, "2": 0x32, "3": 0x33, "4": 0x34}
TABS = [("rules", "1"), ("logs", "2"), ("windows", "3"), ("settings", "4")]

def key_combo(vk):
    u32.keybd_event(0x11, 0, 0, 0); time.sleep(0.03)
    u32.keybd_event(vk, 0, 0, 0); time.sleep(0.03)
    u32.keybd_event(vk, 0, 2, 0); u32.keybd_event(0x11, 0, 2, 0)

def find(timeout=15):
    end = time.time() + timeout
    while time.time() < end:
        h = u32.FindWindowW(None, "DeFilter")
        if h:
            return h
        time.sleep(0.2)
    return 0

def main():
    prefix, theme = sys.argv[1], sys.argv[2]
    w = int(sys.argv[3]) if len(sys.argv) > 3 else 1120
    h = int(sys.argv[4]) if len(sys.argv) > 4 else 740
    cfg_path = os.path.join(OUT, f"verify_{prefix}.json")
    # reuse the user's real rules but force theme; never write the real config
    base = json.load(open(r"E:\de-fillter\defilter_config.json", encoding="utf-8"))
    base["theme"] = theme
    with open(cfg_path, "w", encoding="utf-8") as f:
        json.dump(base, f, ensure_ascii=False, indent=2)
    env = dict(os.environ, DEFILTER_CONFIG=cfg_path)
    p = subprocess.Popen([EXE], env=env)
    hwnd = find()
    if not hwnd:
        print("no window"); p.kill(); return 1
    u32.ShowWindow(hwnd, 9)
    u32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040)
    dpi = u32.GetDpiForWindow(hwnd) / 96.0
    u32.MoveWindow(hwnd, 0, 0, int(w * dpi), int(h * dpi), True)
    u32.SetForegroundWindow(hwnd)
    time.sleep(1.6)
    for name, n in TABS:
        key_combo(VK[n])
        time.sleep(0.9)
        shot_top.grab(hwnd, os.path.join(OUT, f"{prefix}_{name}.png"), 2)
    key_combo(VK["1"])
    time.sleep(0.3)
    p.kill(); time.sleep(1.0)
    return 0

sys.exit(main())
