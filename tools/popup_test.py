"""端到端验证：创建一个标题含「广告弹窗」的假弹窗，看 DeFilter 是否把它关掉。

用法: python tools/popup_test.py [title]
"""
import ctypes
import sys
import time

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32

WS_OVERLAPPEDWINDOW = 0x00CF0000
WS_VISIBLE = 0x10000000
PM_REMOVE = 1

title = sys.argv[1] if len(sys.argv) > 1 else "测试广告弹窗"
user32.CreateWindowExW.restype = ctypes.c_void_p

hwnd = user32.CreateWindowExW(
    0,
    "STATIC",
    title,
    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
    300,
    240,
    420,
    200,
    None,
    None,
    None,
    None,
)
if not hwnd:
    print("CreateWindowExW failed:", kernel32.GetLastError())
    sys.exit(2)

print(f"popup created hwnd={hwnd} title={title!r}")

msg = ctypes.create_string_buffer(64)
start = time.time()
while time.time() - start < 8.0:
    while user32.PeekMessageW(msg, None, 0, 0, PM_REMOVE):
        user32.TranslateMessage(msg)
        user32.DispatchMessageW(msg)
    if not user32.IsWindow(ctypes.c_void_p(hwnd)):
        print(f"WINDOW_CLOSED_AFTER {time.time() - start:.2f}s")
        sys.exit(0)
    time.sleep(0.05)

print("STILL_ALIVE_AFTER_8s (not intercepted)")
user32.DestroyWindow(ctypes.c_void_p(hwnd))
sys.exit(1)
