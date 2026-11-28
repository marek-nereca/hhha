#!/usr/bin/env python3
"""Draws the camera pictures of tools/mock_ha.py (see README.md). Needs Pillow.

    gen_camera_frames.py OUT_DIR
"""
import sys

from PIL import Image, ImageDraw

W, H = 1920, 1080
BACKGROUNDS = [(20, 60, 120), (120, 60, 20), (20, 110, 60)]
CORNER = 120
MARGIN = 40


def frame(number, background):
    image = Image.new("RGB", (W, H), background)
    draw = ImageDraw.Draw(image)
    draw.rectangle([0, 0, W - 1, H - 1], outline=(255, 255, 255), width=8)
    right, bottom = W - MARGIN - CORNER, H - MARGIN - CORNER
    for (x, y), colour in [
        ((MARGIN, MARGIN), (220, 30, 30)),
        ((right, MARGIN), (30, 200, 30)),
        ((MARGIN, bottom), (30, 30, 220)),
        ((right, bottom), (230, 220, 30)),
    ]:
        draw.rectangle([x, y, x + CORNER, y + CORNER], fill=colour)
    for i in range(number):
        x = W // 2 - number * 100 + i * 200 + 20
        draw.rectangle([x, H // 2 - 80, x + 160, H // 2 + 80], fill=(255, 255, 255))
    draw.line([0, 0, W, H], fill=(0, 0, 0), width=4)
    draw.line([0, H, W, 0], fill=(0, 0, 0), width=4)
    return image


if __name__ == "__main__":
    for index, background in enumerate(BACKGROUNDS):
        frame(index + 1, background).save(f"{sys.argv[1]}/camera-{index + 1}.jpg", quality=60, optimize=True)
