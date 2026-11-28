#!/usr/bin/env python3
"""Convert a raw 32-bit BGRA framebuffer dump on stdin to a PNG.

usage: fb2png.py WIDTH HEIGHT STRIDE_BYTES OUT.png
"""
import struct
import sys
import zlib


def chunk(tag, body):
    return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))


def main():
    width, height, stride = (int(a) for a in sys.argv[1:4])
    raw = sys.stdin.buffer.read()
    if len(raw) < stride * height:
        sys.exit(f"short framebuffer read: {len(raw)} of {stride * height} bytes")

    rows = []
    for y in range(height):
        line = raw[y * stride : y * stride + width * 4]
        rgb = bytearray(width * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = line[2::4], line[1::4], line[0::4]
        rows.append(b"\0" + bytes(rgb))

    with open(sys.argv[4], "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        out.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)))
        out.write(chunk(b"IDAT", zlib.compress(b"".join(rows))))
        out.write(chunk(b"IEND", b""))


if __name__ == "__main__":
    main()
