"""Generate a semi-transparent elliptical ground shadow sprite.

Usage:
    python3 generate_shadow.py [--width 96] [--height 32] [--output ../assets/unit_shadow.png]
"""

import argparse
import math

from PIL import Image, ImageDraw, ImageFilter

# Defaults.
DEFAULT_WIDTH = 96
DEFAULT_HEIGHT = 32
SHADOW_ALPHA = 120       # 0–255, controls shadow darkness.
BLUR_RADIUS = 4          # Gaussian blur for soft edges.
PADDING = 8              # Extra pixels around the ellipse for blur bleed.


def main():
    parser = argparse.ArgumentParser(description="Generate ground shadow ellipse PNG")
    parser.add_argument("--width", type=int, default=DEFAULT_WIDTH)
    parser.add_argument("--height", type=int, default=DEFAULT_HEIGHT)
    parser.add_argument("--output", default="../assets/unit_shadow.png")
    args = parser.parse_args()

    img_w = args.width + PADDING * 2
    img_h = args.height + PADDING * 2

    # Create transparent image.
    img = Image.new("RGBA", (img_w, img_h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Draw filled black ellipse with controlled alpha.
    ellipse_bbox = (PADDING, PADDING, PADDING + args.width, PADDING + args.height)
    draw.ellipse(ellipse_bbox, fill=(0, 0, 0, SHADOW_ALPHA))

    # Blur for soft edges.
    img = img.filter(ImageFilter.GaussianBlur(radius=BLUR_RADIUS))

    img.save(args.output)
    print(f"Shadow saved: {args.output} ({img_w}x{img_h})")


if __name__ == "__main__":
    main()
