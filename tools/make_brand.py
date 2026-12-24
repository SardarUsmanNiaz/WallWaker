"""Turns the drawings in assets/brand into the icon files and installer pictures.

The SVG files are the originals. Run this after changing one: python tools/make_brand.py
Needs Pillow, and uses the Edge that comes with Windows to draw them.
"""
import os, subprocess, tempfile
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
EDGE = next(p for v in ("ProgramFiles(x86)", "ProgramFiles")
            if (p := Path(os.environ[v]) / "Microsoft/Edge/Application/msedge.exe").exists())


def draw(html, w, h, scale=1):
    """Pictures a page, keeping what is see-through see-through."""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        page, shot = Path(tmp, "page.html"), Path(tmp, "shot.png")
        page.write_text(f"<!doctype html><style>*{{margin:0}}body{{width:{w}px;height:{h}px;overflow:hidden}}</style>{html}", "utf-8")
        subprocess.run([EDGE, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
                        "--force-prefers-reduced-motion", f"--user-data-dir={tmp}/profile", "--default-background-color=00000000",
                        f"--force-device-scale-factor={scale}", f"--window-size={max(w, 600)},{max(h, 400)}",
                        "--virtual-time-budget=1000", f"--screenshot={shot}", page.as_uri()], check=True, capture_output=True, timeout=40)
        return Image.open(shot).convert("RGBA").crop((0, 0, w * scale, h * scale))


def svg(name): return (BRAND / name).as_uri()


def bitmap(html, w, h, out):
    """The installer only reads plain BMP files."""
    im = draw(html, w, h, 4).resize((w, h), Image.LANCZOS)
    flat = Image.new("RGB", (w, h), "white")
    flat.paste(im, (0, 0), im)
    flat.save(BRAND / out)


big, small = (draw(f'<img src="{svg(n)}" width="1024" height="1024">', 1024, 1024) for n in ("icon.svg", "icon-small.svg"))
# Tiny sizes get their own drawing: a thicker W, a bigger sun and no margin.
sizes = {s: (small if s <= 32 else big).resize((s, s), Image.LANCZOS) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)}
sizes[256].save(ROOT / "assets/icon.ico", sizes=[(s, s) for s in sizes], append_images=[im for s, im in sizes.items() if s != 256])
big.resize((512, 512), Image.LANCZOS).save(ROOT / "assets/icon.png", optimize=True)

bitmap(f'<div style="width:164px;height:314px;position:relative;background:linear-gradient(#1f7f83,#08262e)">'
       f'<img src="{svg("scene.svg")}" style="position:absolute;inset:0;width:164px;height:314px">'
       f'<img src="{svg("word-on-dark.svg")}" style="position:absolute;left:26px;bottom:24px;width:112px"></div>', 164, 314, "installer-side.bmp")
bitmap(f'<div style="width:150px;height:57px;display:grid;place-items:center;background:#fff">'
       f'<img src="{svg("logo-on-light.svg")}" width="126"></div>', 150, 57, "installer-top.bmp")
