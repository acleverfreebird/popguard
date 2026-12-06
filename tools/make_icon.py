#!/usr/bin/env python3
"""生成 installer/popguard.ico（多尺寸，BMP/DIB 编码），像素与 src/ui/icon.rs 的绘制一致。

图标构成：圆角实心方块 + 白色圆环 + 左上到右下的斜杠（「禁止符」），运行时由
icon.rs 程序化绘制成 64×64 RGBA 交给 Win32；这里用同一套 SDF 公式离线渲染成
Windows 图标文件，供安装包与快捷方式使用。

用法（仅需标准库，无第三方依赖）：
    python tools/make_icon.py            # 写 installer/popguard.ico
    python tools/make_icon.py --preview  # 另外在 dist/ 下输出 64px PNG 供肉眼检查
"""

import argparse
import math
import os
import struct
import zlib

# 与 icon.rs 保持一致的基准尺寸与配色（运行中：克制的蓝）
BASE = 64.0
BG = (45, 108, 200)
SIZES = (16, 24, 32, 48, 64)


def coverage(d):
    """有符号距离 → 覆盖率，1px 抗锯齿，与 icon.rs 的 cov() 相同。"""
    t = min(max(0.5 - d, 0.0), 1.0)
    return t * t * (3.0 - 2.0 * t)


def render(size):
    """返回自上而下的 RGBA 行数据（每像素 4 字节）。"""
    s = float(size)
    c = s * 0.5
    half = s * 0.5 - s / BASE  # 与 64px 版一样留 1px 透明边
    corner = 14.0 * s / BASE
    ring_r = 17.5 * s / BASE
    band = 5.0 * s / BASE
    inv_sqrt2 = 1.0 / math.sqrt(2.0)

    out = bytearray(size * size * 4)
    i = 0
    for y in range(size):
        py = y + 0.5
        for x in range(size):
            px = x + 0.5

            # 圆角方形 SDF
            qx = abs(px - c) - (half - corner)
            qy = abs(py - c) - (half - corner)
            d_box = math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - corner
            a_bg = coverage(d_box)

            # 圆环
            dist = math.hypot(px - c, py - c)
            dr = dist - ring_r
            ring = coverage(dr - band * 0.5) * coverage(-dr - band * 0.5)

            # 斜杠：限制在圆环外缘以内
            db = abs((px - c) - (py - c)) * inv_sqrt2
            inside = coverage(dist - (ring_r + band * 0.5 - 0.5 * s / BASE))
            bar = coverage(db - band * 0.5) * inside

            m = max(ring, bar)
            out[i + 0] = int(BG[0] + (255 - BG[0]) * m)
            out[i + 1] = int(BG[1] + (255 - BG[1]) * m)
            out[i + 2] = int(BG[2] + (255 - BG[2]) * m)
            out[i + 3] = int(a_bg * 255.0)
            i += 4
    return out


def dib(size, rgba):
    """ICO 内的 BMP 条目：BITMAPINFOHEADER + 自下而上的 BGRA + 1bpp AND 掩码。"""
    header = struct.pack(
        "<IiiHHIIiiII",
        40,          # biSize
        size,        # biWidth
        size * 2,    # biHeight（XOR + AND 两段）
        1,           # biPlanes
        32,          # biBitCount
        0,           # biCompression = BI_RGB
        0,           # biSizeImage
        0, 0, 0, 0,  # 分辨率与调色板
    )
    pixels = bytearray()
    for y in range(size - 1, -1, -1):
        row = y * size * 4
        for x in range(size):
            r, g, b, a = rgba[row + x * 4: row + x * 4 + 4]
            pixels += bytes((b, g, r, a))

    # AND 掩码：全 0 表示不透明（透明度交给 alpha 通道），每行按 4 字节对齐
    stride = ((size + 31) // 32) * 4
    mask = bytes(stride * size)
    return header + bytes(pixels) + mask


def build_ico():
    images = [(size, dib(size, render(size))) for size in SIZES]
    head = struct.pack("<HHH", 0, 1, len(images))
    entries = b""
    offset = len(head) + 16 * len(images)
    for size, data in images:
        entries += struct.pack(
            "<BBBBHHII",
            size if size < 256 else 0,
            size if size < 256 else 0,
            0,   # 调色板颜色数
            0,   # 保留
            1,   # 色彩平面
            32,  # 位深
            len(data),
            offset,
        )
        offset += len(data)
    return head + entries + b"".join(data for _, data in images)


def png(size, rgba):
    """预览用 PNG（标准库 zlib，不做过滤）。"""
    raw = bytearray()
    for y in range(size):
        raw.append(0)  # filter: none
        raw += rgba[y * size * 4: (y + 1) * size * 4]

    def chunk(tag, data):
        body = tag + data
        return (
            struct.pack(">I", len(data))
            + body
            + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--preview", action="store_true", help="额外输出 64px PNG 预览")
    args = ap.parse_args()

    here = os.path.dirname(os.path.abspath(__file__))
    root = os.path.dirname(here)
    target = os.path.join(root, "installer", "popguard.ico")
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with open(target, "wb") as f:
        f.write(build_ico())
    print(f"wrote {target} ({os.path.getsize(target)} bytes, sizes={SIZES})")

    if args.preview:
        out = os.path.join(root, "dist", "icon-64.png")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "wb") as f:
            f.write(png(64, render(64)))
        print(f"wrote {out}")


if __name__ == "__main__":
    main()
