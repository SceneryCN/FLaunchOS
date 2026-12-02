#!/usr/bin/env python3
"""把 logo 排成 macOS 26/27 认得的应用图标。

系统看到“画布被铺满、圆角还透着底”的旧式 icns，会把它缩小，再垫一块灰色圆角底板，
看起来就是图标和边界之间空一圈。系统自己的图标是另一种画法：1024 的画布正中
放一块 824 的不透明圆角方形（四周各留 100 像素、圆角半径约 185），边缘完全不透明、
不带阴影。这样系统就直接采用这块形状，不再加底板，图标会撑满图标槽。

用法：scripts/compose_icon.py 源.png 目标.png
"""

import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

CANVAS = 1024
BODY = 824
MARGIN = (CANVAS - BODY) // 2
CORNER_RADIUS = 185


def decode_png(path):
    data = Path(path).read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path} 不是 PNG")
    offset = 8
    width = height = color = None
    compressed = b""
    while offset < len(data):
        length = struct.unpack(">I", data[offset : offset + 4])[0]
        kind = data[offset + 4 : offset + 8]
        chunk = data[offset + 8 : offset + 8 + length]
        if kind == b"IHDR":
            width, height, _bit, color = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            compressed += chunk
        elif kind == b"IEND":
            break
        offset += 12 + length
    if color != 6:
        raise SystemExit(f"{path} 需要带透明通道的 PNG")

    raw = zlib.decompress(compressed)
    channels = 4
    stride = width * channels
    rows = []
    previous = bytearray(stride)
    cursor = 0
    for _y in range(height):
        filter_type = raw[cursor]
        cursor += 1
        row = bytearray(raw[cursor : cursor + stride])
        cursor += stride
        for index in range(stride):
            left = row[index - channels] if index >= channels else 0
            up = previous[index]
            up_left = previous[index - channels] if index >= channels else 0
            value = row[index]
            if filter_type == 1:
                value = (value + left) & 255
            elif filter_type == 2:
                value = (value + up) & 255
            elif filter_type == 3:
                value = (value + (left + up) // 2) & 255
            elif filter_type == 4:
                estimate = left + up - up_left
                value = (value + min((left, up, up_left), key=lambda candidate: abs(estimate - candidate))) & 255
            row[index] = value
        previous = row
        rows.append(row)
    return width, height, rows


def write_png(path, width, height, pixels):
    def chunk(kind, payload):
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + bytes(pixels[y * width * 4 : (y + 1) * width * 4]) for y in range(height))
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    Path(path).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def inside_rounded_square(x, y):
    """像素中心是否落在圆角方形内。用像素中心判断，边界非内即外，不留半透明边。"""
    local_x = x + 0.5 - MARGIN
    local_y = y + 0.5 - MARGIN
    half = BODY / 2
    dx = abs(local_x - half) - (half - CORNER_RADIUS)
    dy = abs(local_y - half) - (half - CORNER_RADIUS)
    outside = (max(dx, 0) ** 2 + max(dy, 0) ** 2) ** 0.5
    inside = min(max(dx, dy), 0)
    # 距离再减去圆角半径，才是到圆角方形边界的距离；负数表示在形状内部。
    return outside + inside - CORNER_RADIUS < 0


def average_opaque_color(rows):
    total = [0, 0, 0]
    count = 0
    for row in rows:
        for index in range(0, len(row), 16):
            if row[index + 3] > 220:
                total[0] += row[index]
                total[1] += row[index + 1]
                total[2] += row[index + 2]
                count += 1
    if count == 0:
        return (255, 255, 255)
    return tuple(channel // count for channel in total)


def compose(source, destination):
    with tempfile.TemporaryDirectory() as directory:
        scaled = Path(directory) / "scaled.png"
        subprocess.run(["sips", "-z", str(BODY), str(BODY), source, "--out", str(scaled)], check=True, stdout=subprocess.DEVNULL)
        _width, _height, rows = decode_png(scaled)

    background = average_opaque_color(rows)
    pixels = bytearray(CANVAS * CANVAS * 4)
    for y in range(CANVAS):
        for x in range(CANVAS):
            if not inside_rounded_square(x, y):
                continue
            sample_x = min(max(x - MARGIN, 0), BODY - 1)
            sample_y = min(max(y - MARGIN, 0), BODY - 1)
            row = rows[sample_y]
            offset = sample_x * 4
            alpha = row[offset + 3] / 255
            index = (y * CANVAS + x) * 4
            for channel in range(3):
                pixels[index + channel] = round(row[offset + channel] * alpha + background[channel] * (1 - alpha))
            pixels[index + 3] = 255
    write_png(destination, CANVAS, CANVAS, pixels)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("用法：compose_icon.py 源.png 目标.png")
    compose(sys.argv[1], sys.argv[2])
