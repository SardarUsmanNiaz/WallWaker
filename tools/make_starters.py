"""Paints the starter pictures and their exact depth maps. Needs numpy and Pillow.

    python tools/make_starters.py assets/starters
"""
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

W, H = 2880, 1620
Y, X = np.mgrid[0:H, 0:W].astype(np.float32)
U, V = X / H, Y / H  # square units, V down


def noise1(x, rng, n=4096):
    table = rng.random(n).astype(np.float32)
    i = np.floor(x).astype(int)
    f = x - i
    f = f * f * (3 - 2 * f)
    return table[i % n] * (1 - f) + table[(i + 1) % n] * f


def ridge(x, rng, octaves=7, rough=0.5):
    total, amp, freq = 0.0, 1.0, 1.0
    for _ in range(octaves):
        total = total + amp * (noise1(x * freq + rng.random() * 999, rng) - 0.5)
        amp, freq = amp * rough, freq * 2.03
    return total


def noise2(scale, rng, octaves=5):
    out = np.zeros((H, W), np.float32)
    amp = 0.5
    for o in range(octaves):
        s = scale * 2**o
        small = rng.random((max(2, int(s) + 2), max(2, int(s * W / H) + 2))).astype(np.float32)
        out += amp * np.asarray(Image.fromarray(small).resize((W, H), Image.BICUBIC))
        amp *= 0.5
    return out


def mix(a, b, t):
    t = np.clip(t, 0, 1)[..., None]
    return np.asarray(a, np.float32) * (1 - t) + np.asarray(b, np.float32) * t


def soft(line, width=260):
    """A smoothed copy of a ridge, so haze below it has no vertical streaks."""
    pad = np.pad(line, width, "edge")
    return np.convolve(pad, np.hanning(2 * width + 1) / np.hanning(2 * width + 1).sum(), "valid")


class Scene:
    def __init__(self, seed):
        self.rng = np.random.default_rng(seed)
        self.c = np.zeros((H, W, 3), np.float32)
        self.d = np.zeros((H, W), np.float32)

    def put(self, mask, color, depth):
        m = np.clip(mask, 0, 1)
        self.c = self.c * (1 - m[..., None]) + np.asarray(color, np.float32) * m[..., None]
        self.d = np.where(m > 0.5, depth, self.d)

    def below(self, line):
        return np.clip((V - line[None, :]) * H + 0.5, 0, 1)

    def pines(self, base, height, spacing, color, depth, chance=1.0, keep=None):
        """A row of firs standing on the line `base` (one value per column)."""
        mask = np.zeros((H, W), np.float32)
        x = -0.1
        while x < W / H + 0.1:
            x += spacing * self.rng.uniform(0.35, 1.3)
            if self.rng.random() > chance or (keep and not keep(x)):
                continue
            h = height * self.rng.uniform(0.55, 1.15)
            foot = base[int(np.clip(x * H, 0, W - 1))] + 0.012
            x0, x1 = int(max(0, (x - h * 0.3) * H)), int(min(W, (x + h * 0.3) * H))
            y0, y1 = int(max(0, (foot - h) * H)), int(min(H, foot * H + 2))
            if x1 <= x0 or y1 <= y0:
                continue
            u, v = U[y0:y1, x0:x1] - x, np.clip((V[y0:y1, x0:x1] - (foot - h)) / h, 0, 1)
            tiers = 9 + int(self.rng.integers(0, 5))
            saw = (v * tiers) % 1.0
            jag = noise1(v * 70 + np.sign(u) * 37 + x * 100, self.rng) * 0.35
            wide = h * 0.20 * v**0.85 * (0.45 + 0.55 * saw + jag * saw) * np.clip(v * 14, 0.25, 1)
            body = np.clip((wide - np.abs(u)) * H + 0.5, 0, 1) * (v < 0.94) * (v > 0)
            trunk = np.clip((h * 0.012 - np.abs(u)) * H + 0.5, 0, 1) * (v > 0.05)
            mask[y0:y1, x0:x1] = np.maximum(mask[y0:y1, x0:x1], np.maximum(body, trunk))
        self.put(mask, color, depth)

    def grass(self, base, height, color, depth, count):
        """Blades of grass along the bottom edge."""
        mask = np.zeros((H, W), np.float32)
        for _ in range(count):
            x, h = self.rng.uniform(0, W / H), height * self.rng.uniform(0.3, 1)
            lean, foot = self.rng.normal(0, 0.35) * h, base + 0.02
            x0, x1 = int(max(0, (x - h) * H)), int(min(W, (x + h) * H))
            y0 = int(max(0, (foot - h) * H))
            u, t = U[y0:, x0:x1] - x, np.clip((foot - V[y0:, x0:x1]) / h, 0, 1)
            blade = np.clip((0.0022 * (1 - t) - np.abs(u - lean * t * t)) * H + 0.5, 0, 1) * (t < 1)
            mask[y0:, x0:x1] = np.maximum(mask[y0:, x0:x1], blade)
        self.put(mask, color, depth)

    def save(self, folder, name):
        out = Path(folder) / name
        out.mkdir(parents=True, exist_ok=True)
        c = np.clip(self.c, 0, 1)
        c = c + self.rng.normal(0, 0.0045, c.shape[:2])[..., None]
        srgb = np.where(c <= 0.0031308, c * 12.92, 1.055 * np.clip(c, 1e-6, 1) ** (1 / 2.4) - 0.055)
        picture = Image.fromarray((np.clip(srgb, 0, 1) * 255 + 0.5).astype(np.uint8))
        picture.save(out / "image.jpg", quality=91, subsampling=0)
        # Grow near things a little, so the camera shift never tears their edges.
        d8 = Image.fromarray((np.clip(self.d, 0, 1) * 255).astype(np.uint8)).resize((960, 540), Image.BOX)
        d8 = d8.filter(ImageFilter.MaxFilter(5))
        d = np.asarray(d8, np.float32)
        kernel = np.exp(-np.arange(-5, 6) ** 2 / (2 * 1.6**2))
        kernel /= kernel.sum()
        for axis in (0, 1):  # Pillow can't blur more than 8 bits
            pad = [(5, 5) if a == axis else (0, 0) for a in (0, 1)]
            d = np.apply_along_axis(np.convolve, axis, np.pad(d, pad, "edge"), kernel, "valid")
        Image.fromarray((np.clip(d / 255, 0, 1) * 65535).astype(np.uint16)).save(out / "depth.png")


def x_line(scale=1.0):
    return np.arange(W, dtype=np.float32) / H * scale


def moonlit(folder):
    s = Scene(11)
    s.c = mix((0.006, 0.012, 0.045), (0.060, 0.105, 0.22), V / 0.62)
    stars = s.rng.random((H, W)) > 0.99965
    s.c += (stars * s.rng.random((H, W)) * np.clip(1 - V * 1.9, 0, 1))[..., None] * np.array([0.8, 0.9, 1.0])
    mx, my = 1.22, 0.235
    r = np.hypot(U - mx, V - my)
    s.c += (np.exp(-r * 5.5) * 0.13 + np.exp(-r * 17) * 0.2)[..., None] * np.array([0.72, 0.84, 1.0])
    crater = noise2(26, s.rng, 4)
    s.put(np.clip((0.066 - r) * H + 0.5, 0, 1), (np.array([0.95, 0.94, 0.86])[None, None] * (0.62 + 0.42 * crater[..., None])), 0)
    cloud = noise2(3.2, s.rng, 6)
    band = np.clip((cloud - 0.52) * 3.2, 0, 1) * np.exp(-((V - 0.33) / 0.12) ** 2)
    s.c = mix(s.c, (0.16, 0.20, 0.32), band * 0.55)
    shore = 0.70
    for i, (top, amp, depth) in enumerate([(0.50, 0.17, 0.10), (0.565, 0.13, 0.20), (0.63, 0.09, 0.32)]):
        line = top + amp * ridge(x_line(1.5 + i * 0.7), s.rng)
        tone = np.array([(0.040, 0.070, 0.145), (0.022, 0.042, 0.092), (0.011, 0.022, 0.050)][i])
        s.put(s.below(line), mix(tone, (0.09, 0.14, 0.24), np.clip((V - soft(line)[None, :]) * 5, 0, 1) * 0.55), depth)
        if i == 2:
            s.pines(line, 0.055, 0.016, tone * 0.8, depth)
    # The lake mirrors everything above it.
    row = np.clip((2 * shore - V) * H, 0, H - 1)
    ripple = (noise2(9, s.rng, 3) - 0.45) * np.clip(V - shore, 0, 1) * 170
    streak = np.asarray(Image.fromarray(s.rng.random((420, 40)).astype(np.float32)).resize((W, H), Image.BICUBIC)) - 0.5
    col = np.clip(X + ripple + streak * 46 * np.clip((V - shore) * 5, 0, 1), 0, W - 1)
    mirror = s.c[row.astype(int), col.astype(int)] * 0.62 + np.array([0.004, 0.010, 0.022])
    glitter = np.exp(-((U - mx) / (0.035 + (V - shore) * 0.30)) ** 2) * np.clip(streak * 3.2, 0, 1) * (V > shore)
    mirror += glitter[..., None] * np.array([0.50, 0.55, 0.58])
    s.put((V > shore).astype(np.float32), mirror, 0)
    s.d = np.where(V > shore, 0.34 + (V - shore) * 1.35, s.d)
    s.c += np.exp(-((V - shore) / 0.022) ** 2)[..., None] * np.array([0.05, 0.075, 0.12])
    bank = 0.90 + 0.10 * ridge(x_line(1.3), s.rng) + 0.13 * np.exp(-((x_line() - 0.95) / 0.42) ** 2)
    s.put(s.below(bank), (0.0035, 0.0065, 0.014), 0.80)
    s.pines(bank, 0.52, 0.085, (0.0030, 0.0058, 0.0125), 0.82, keep=lambda x: x < 0.50 or x > 1.52)
    s.pines(bank + 0.05, 0.80, 0.16, (0.0016, 0.0030, 0.0065), 0.97, keep=lambda x: x < 0.20 or x > 1.68)
    s.save(folder, "moonlit-lake")


def golden(folder):
    s = Scene(23)
    sx, sy = 0.62, 0.40
    r = np.hypot(U - sx, V - sy)
    s.c = mix((0.16, 0.24, 0.44), (0.98, 0.52, 0.25), V / 0.55)
    s.c += (np.exp(-r * 3.2) * 0.42 + np.exp(-r * 12) * 0.5)[..., None] * np.array([1.0, 0.68, 0.36])
    cloud = np.clip((noise2(2.4, s.rng, 6) - 0.50) * 3, 0, 1) * np.exp(-((V - 0.17) / 0.12) ** 2)
    s.c = mix(s.c, (1.0, 0.62, 0.48), cloud * 0.6)
    s.c = mix(s.c, (1.0, 0.95, 0.80), np.clip((0.045 - r) * H * 0.4 + 0.5, 0, 1))
    haze = np.array([0.93, 0.50, 0.27])
    n = 7
    for i in range(n):
        t = i / (n - 1)
        line = 0.46 + 0.40 * t**1.15 + (0.17 - 0.06 * t) * ridge(x_line(1.3 + 0.35 * i), s.rng)
        tone = haze * (1 - t) ** 1.5 * 0.55 + np.array([0.030, 0.034, 0.022]) * (0.35 + t)
        glow = np.exp(-((U - sx) / 0.55) ** 2) * (1 - t) * 0.5
        lit = mix(tone, haze, np.clip((V - soft(line)[None, :]) * (7 - 3 * t), 0, 1) * (0.72 - 0.6 * t) + glow * 0.35)
        depth = 0.10 + 0.62 * t
        s.put(s.below(line), lit, depth)
        if i >= 2:
            s.pines(line, 0.022 + 0.085 * t * t, 0.010 + 0.022 * t, tone * 0.72, depth + 0.02, chance=0.35 + 0.5 * t)
    s.grass(0.985, 0.19, (0.016, 0.013, 0.007), 0.97, 2600)
    s.save(folder, "golden-valley")


def cabin(folder):
    s = Scene(37)
    s.c = mix((0.055, 0.085, 0.20), (0.42, 0.40, 0.52), V / 0.60)
    for i in range(3):
        line = 0.40 + 0.075 * i + (0.26 - 0.07 * i) * ridge(x_line(1.6 + 0.6 * i), s.rng, 8, 0.52)
        rock = np.array([(0.24, 0.27, 0.39), (0.17, 0.205, 0.32), (0.12, 0.15, 0.25)][i])
        snow = np.clip((noise2(22, s.rng, 5) - 0.40 - (V - soft(line)[None, :]) * 1.6) * 7, 0, 1)
        s.put(s.below(line), mix(mix(rock, (0.62, 0.67, 0.80), snow * 0.75), (0.40, 0.41, 0.54), np.clip((V - soft(line)[None, :]) * 3.6, 0, 1) * 0.8), 0.10 + 0.09 * i)
    hill = 0.655 + 0.05 * ridge(x_line(1.1), s.rng, 3)
    s.pines(hill, 0.12, 0.018, (0.050, 0.075, 0.115), 0.36)
    s.put(s.below(hill), mix((0.44, 0.50, 0.66), (0.60, 0.66, 0.80), (V - 0.65) * 5), 0.42)
    s.pines(hill + 0.045, 0.20, 0.07, (0.026, 0.045, 0.070), 0.50, keep=lambda x: x < 0.72 or x > 1.28)
    field = 0.745 + 0.045 * ridge(x_line(0.9), s.rng, 3)
    s.put(s.below(field), mix((0.40, 0.46, 0.63), (0.62, 0.68, 0.82), (V - 0.74) * 4 + (noise2(6, s.rng, 4) - 0.5) * 0.5), 0.58)
    cx, floor = 1.0, 0.775
    wall = (np.abs(U - cx) < 0.115) & (V > floor - 0.105) & (V < floor)
    planks = 0.75 + 0.25 * ((V * 95) % 1 > 0.14)
    s.put(wall.astype(np.float32), np.array([0.085, 0.045, 0.027]) * planks[..., None], 0.62)
    roof_y = floor - 0.105 - (0.155 - np.abs(U - cx)) * 0.72
    s.put(((np.abs(U - cx) < 0.155) & (V > roof_y) & (V < floor - 0.095)).astype(np.float32), (0.075, 0.042, 0.028), 0.62)
    s.put(((np.abs(U - cx) < 0.162) & (V > roof_y - 0.020) & (V < roof_y + 0.006)).astype(np.float32), (0.74, 0.79, 0.90), 0.63)
    s.put(((np.abs(U - cx - 0.075) < 0.014) & (V > floor - 0.245) & (V < floor - 0.14)).astype(np.float32), (0.10, 0.075, 0.070), 0.61)
    for wx in (cx - 0.062, cx + 0.062):
        pane = (np.abs(U - wx) < 0.024) & (np.abs(V - floor + 0.058) < 0.024)
        bars = (np.abs(U - wx) > 0.0016) & (np.abs(V - floor + 0.058) > 0.0016)
        s.put((pane & bars).astype(np.float32), (1.0, 0.63, 0.23), 0.62)
        rr = np.hypot(U - wx, V - floor + 0.058)
        s.c += (np.exp(-rr * 17) * 0.30)[..., None] * np.array([1.0, 0.50, 0.17])
        spill = np.exp(-((U - wx) / (0.03 + np.clip(V - floor, 0, 1) * 0.8)) ** 2 - np.clip(V - floor, 0, 1) * 13) * (V > floor)
        s.c += spill[..., None] * np.array([0.34, 0.17, 0.045])
    s.put(((np.abs(U - cx) < 0.021) & (V > floor - 0.075) & (V < floor)).astype(np.float32), (0.040, 0.022, 0.016), 0.62)
    front = 0.93 + 0.06 * ridge(x_line(0.8), s.rng, 3)
    s.pines(front + 0.02, 0.74, 0.13, (0.010, 0.018, 0.030), 0.88, keep=lambda x: x < 0.34 or x > 1.58)
    s.put(s.below(front), mix((0.34, 0.40, 0.57), (0.50, 0.56, 0.72), (V - 0.92) * 9), 0.95)
    s.save(folder, "winter-cabin")


if __name__ == "__main__":
    folder = sys.argv[1] if len(sys.argv) > 1 else "assets/starters"
    with ProcessPoolExecutor(3) as pool:
        for job in [pool.submit(f, folder) for f in (moonlit, golden, cabin)]:
            job.result()
