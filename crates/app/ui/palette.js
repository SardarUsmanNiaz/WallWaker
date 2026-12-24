// Reads a picture's own colours so the window can wear them.

function oklch([r, g, b]) {
  const [R, G, B] = [r, g, b].map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
  const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
  const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const c = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return {
    light: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    chroma: Math.hypot(a, c),
    a,
    b: c,
  };
}

const degrees = (a, b) => ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360;

/** @returns shadows (for surfaces), glow (for the accent), and how much shade text needs (dim). */
export function palette(image) {
  const canvas = new OffscreenCanvas(48, 27);
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(image, 0, 0, 48, 27);
  const { data } = ctx.getImageData(0, 0, 48, 27);
  const shade = { a: 0, b: 0, weight: 0 };
  let best = { score: -1 };
  let low = 0; // how bright it is down where the controls are
  for (let i = 0; i < data.length; i += 4) {
    const c = oklch([data[i], data[i + 1], data[i + 2]]);
    const weight = 1.15 - c.light;
    shade.a += c.a * weight;
    shade.b += c.b * weight;
    shade.weight += weight;
    if (i >= data.length / 2) low += c.light / (data.length / 8);
    // The accent is the most colourful bright thing in view: a sun, a window, an aurora.
    const score = c.light * 0.9 + Math.min(c.chroma, 0.16) * 3.2;
    if (score > best.score) best = { score, ...c };
  }
  const [a, b] = [shade.a / shade.weight, shade.b / shade.weight];
  return {
    hue: degrees(a, b),
    chroma: Math.min(0.055, Math.max(0.012, Math.hypot(a, b) * 0.75)),
    dim: Math.min(1, Math.max(0, (low - 0.3) / 0.45)),
    glowHue: degrees(best.a, best.b),
    glowChroma: Math.min(0.13, Math.max(0.03, best.chroma)),
  };
}

/** Turns the short way round the colour wheel. */
export function nearestTurn(from, to) {
  return from + ((((to - from) % 360) + 540) % 360) - 180;
}
