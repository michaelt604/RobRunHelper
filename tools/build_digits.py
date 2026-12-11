"""Builds the digit shapes used to read stack counts off item tiles.

The game draws the count in Roboto Condensed. Each digit is drawn large, cut to its own
outline and shrunk to an 8 by 12 grid, which is what `crates/core/src/vision/stacks.rs`
compares against. Usage: python3 tools/build_digits.py RobotoCondensed[wght].ttf
Prints Rust source for the `DIGITS` table.
"""
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

W, H = 8, 12
font = ImageFont.truetype(sys.argv[1], 96)
font.set_variation_by_axes([float(sys.argv[2]) if len(sys.argv) > 2 else 600.0])
print("/// (width / height of the digit's outline, its shape on an 8 by 12 grid). Built by tools/build_digits.py.")
print("const DIGITS: [(f32, [u8; 96]); 10] = [")
for d in "0123456789":
    im = Image.new("L", (160, 160), 0)
    ImageDraw.Draw(im).text((30, 20), d, font=font, fill=255)
    a = np.asarray(im)
    ys, xs = np.where(a > 128)
    crop = im.crop((xs.min(), ys.min(), xs.max() + 1, ys.max() + 1))
    small = np.asarray(crop.resize((W, H), Image.BOX))
    aspect = crop.size[0] / crop.size[1]
    print(f"    ({aspect:.3f}, [{', '.join(str(v) for v in small.flatten())}]),")
print("];")
