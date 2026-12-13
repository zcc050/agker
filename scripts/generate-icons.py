#!/usr/bin/env python3
"""Generate original Agker geometric icons. Optional tool: requires Pillow.

No fonts, upstream artwork or external assets. Output is included in the tree,
so normal application compilation and FPK assembly do not require Pillow.
"""
from pathlib import Path
from PIL import Image, ImageDraw

root = Path(__file__).resolve().parents[1] / 'fpk' / 'src'
image = Image.new('RGBA', (1024, 1024), (0, 0, 0, 0))
draw = ImageDraw.Draw(image)
draw.rounded_rectangle((16, 16, 1008, 1008), radius=224, fill='#102033')
# Three separate nodes feeding one workspace, joined by a central spine.
draw.line((288, 300, 512, 512, 736, 300), fill='#62D6CE', width=44)
draw.line((512, 512, 512, 738), fill='#62D6CE', width=44)
for x, y in ((288, 300), (736, 300), (512, 738)):
    draw.ellipse((x-104, y-104, x+104, y+104), fill='#62D6CE')
draw.rounded_rectangle((402, 402, 622, 622), radius=48, fill='#FFFFFF')
for path, size in [('ICON.PNG', 256), ('ICON_256.PNG', 256),
                   ('app/ui/images/icon_256.png', 256),
                   ('app/ui/images/icon_64.png', 64)]:
    target = root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    image.resize((size, size), Image.Resampling.LANCZOS).save(target)
