"""Draws the placeholder icon: a moon over two ridges. Replaced when branding is decided."""
import sys
from PIL import Image, ImageDraw, ImageFilter

N = 1024
img = Image.new("RGBA", (N, N))
sky = Image.new("RGBA", (N, N))
d = ImageDraw.Draw(sky)
for y in range(N):
    t = y / N
    d.line([(0, y), (N, y)], fill=(int(28 + 215 * t**1.6), int(30 + 95 * t**1.3), int(86 + 30 * t), 255))
glow = Image.new("RGBA", (N, N))
ImageDraw.Draw(glow).ellipse([500, 170, 840, 510], fill=(255, 236, 200, 150))
sky.alpha_composite(glow.filter(ImageFilter.GaussianBlur(70)))
d.ellipse([560, 230, 780, 450], fill=(255, 246, 224, 255))
d.polygon([(0, 740), (300, 430), (520, 660), (700, 540), (N, 800), (N, N), (0, N)], fill=(104, 48, 98, 255))
d.polygon([(0, 900), (240, 700), (470, 860), (760, 660), (N, 850), (N, N), (0, N)], fill=(30, 18, 52, 255))
mask = Image.new("L", (N, N))
ImageDraw.Draw(mask).rounded_rectangle([40, 40, N - 40, N - 40], 220, fill=255)
img.paste(sky, (0, 0), mask)
out = sys.argv[1]
img.resize((256, 256), Image.LANCZOS).save(f"{out}/icon.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 48, 64, 128, 256)])
img.resize((512, 512), Image.LANCZOS).save(f"{out}/icon.png")
