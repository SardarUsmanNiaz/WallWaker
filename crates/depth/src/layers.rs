//! Turns a picture and its rough depth map into two layers: the picture with a depth map that
//! follows its edges, and what is probably behind its near things. When the view moves, the
//! second layer shows through the gaps instead of a smear.
use crate::DepthImage;
use image::{ImageBuffer, Luma, RgbImage, RgbaImage, imageops::FilterType};
use std::{collections::VecDeque, ops::Range};

/// Longest side of both layers. Edges need more detail than the depth estimate has.
const LONGEST: u32 = 1280;
/// How far things can shift against each other, as a part of the picture's longest side.
const REACH: f32 = 0.045;
/// Nearer than what is around it by this much counts as standing in front of it.
const CLIFF: f32 = 0.07;

pub struct Layers {
    /// White is near, black is far, with crisp edges. Exactly 0 means open sky.
    pub depth: DepthImage,
    /// The picture with near things painted out around their edges. Alpha is its depth.
    pub behind: RgbaImage,
}

/// A plane of numbers, row by row.
#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Plane {
    /// Fills a plane using every core, a band of rows each.
    fn from_rows(w: usize, h: usize, row: impl Fn(usize, &mut [f32]) + Sync) -> Self {
        let mut v = vec![0.0; w * h];
        for_rows(&mut v, w, row);
        Self { w, h, v }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.v[y * self.w + x]
    }

    /// The smallest or largest value within `r`, one axis at a time.
    fn window(&self, r: usize, pick: fn(f32, f32) -> f32) -> Self {
        let (w, h) = (self.w, self.h);
        let near = |i: usize, n: usize| -> Range<usize> { i.saturating_sub(r)..(i + r + 1).min(n) };
        let across = Self::from_rows(w, h, |y, out| {
            let row = &self.v[y * w..][..w];
            for (x, o) in out.iter_mut().enumerate() {
                *o = row[near(x, w)].iter().copied().fold(row[x], pick);
            }
        });
        Self::from_rows(w, h, |y, out| {
            out.copy_from_slice(&across.v[y * w..][..w]);
            for j in near(y, h) {
                for (o, v) in out.iter_mut().zip(&across.v[j * w..]) {
                    *o = pick(*o, *v);
                }
            }
        })
    }

    fn lowest(&self, r: usize) -> Self {
        self.window(r, f32::min)
    }
    fn highest(&self, r: usize) -> Self {
        self.window(r, f32::max)
    }

    /// Blends each value a little with its neighbours, which takes the steps out of slanted edges.
    fn softened(&self) -> Self {
        let (w, h) = (self.w, self.h);
        let across = Self::from_rows(w, h, |y, out| {
            for (x, o) in out.iter_mut().enumerate() {
                *o = (self.at(x.saturating_sub(1), y) + 2.0 * self.at(x, y) + self.at((x + 1).min(w - 1), y)) / 4.0;
            }
        });
        Self::from_rows(w, h, |y, out| {
            for (x, o) in out.iter_mut().enumerate() {
                *o = (across.at(x, y.saturating_sub(1)) + 2.0 * across.at(x, y) + across.at(x, (y + 1).min(h - 1))) / 4.0;
            }
        })
    }
}

fn for_rows<T: Send>(data: &mut [T], w: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    let h = data.len() / w;
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let band = h.div_ceil(cores).max(1);
    let row = &row;
    std::thread::scope(|scope| {
        for (b, rows) in data.chunks_mut(band * w).enumerate() {
            scope.spawn(move || rows.chunks_mut(w).enumerate().for_each(|(i, r)| row(b * band + i, r)));
        }
    });
}

pub fn split(picture: &RgbImage, depth: &DepthImage) -> Layers {
    let scale = (LONGEST as f32 / picture.width().max(picture.height()) as f32).min(1.0);
    let side = |n: u32| ((n as f32 * scale).round() as u32).max(1);
    let (w, h) = (side(picture.width()), side(picture.height()));
    let color = image::imageops::resize(picture, w, h, FilterType::CatmullRom);
    let rough = image::imageops::resize(depth, w, h, FilterType::Triangle);
    let rough = Plane { w: w as usize, h: h as usize, v: rough.pixels().map(|p| p[0] as f32 / 65535.0).collect() };
    // How many of these pixels one pixel of the estimate covers.
    let coarse = w as f32 / depth.width().max(1) as f32;

    let sharp = if coarse > 1.05 { sharpen(&color, &rough, coarse) } else { rough };
    // Edge pixels are a mix of both sides. They look right when they move with the near side.
    let sharp = sharp.highest(1).softened();
    let behind = paint_out(&color, &sharp);
    let sharp = mark_sky(&color, sharp);
    let to_u16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
    Layers { depth: ImageBuffer::from_fn(w, h, |x, y| Luma([to_u16(sharp.at(x as usize, y as usize))])), behind }
}

/// Moves blurry depth edges onto the picture's own edges: near a cliff every pixel joins the
/// side whose colours it shares.
fn sharpen(color: &RgbImage, rough: &Plane, coarse: f32) -> Plane {
    let r = (coarse * 3.0).round().clamp(2.0, 9.0) as usize;
    let (low, high) = (rough.lowest(r), rough.highest(r));
    let pixel = |x: usize, y: usize| color.get_pixel(x as u32, y as u32).0.map(f32::from);
    let mut sharp = Plane::from_rows(rough.w, rough.h, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let (d, lo, hi) = (rough.at(x, y), low.at(x, y), high.at(x, y));
            let gap = hi - lo;
            if gap < CLIFF {
                *o = d;
                continue;
            }
            let here = pixel(x, y);
            let (mut near, mut far) = (0.0f32, 0.0f32);
            let (mut near_n, mut far_n) = (1e-6f32, 1e-6f32);
            for j in (y.saturating_sub(r * 2)..(y + r * 2 + 1).min(rough.h)).step_by(2) {
                for i in (x.saturating_sub(r * 2)..(x + r * 2 + 1).min(rough.w)).step_by(2) {
                    let side = (rough.at(i, j) - lo) / gap;
                    let c = pixel(i, j);
                    let off = (0..3).map(|k| (c[k] - here[k]).powi(2)).sum::<f32>();
                    let alike = (-off / (2.0 * 18.0 * 18.0)).exp() + 1e-4;
                    // Only pixels that are clearly on one side get a vote.
                    if side > 0.8 {
                        near += alike;
                        near_n += 1.0;
                    } else if side < 0.2 {
                        far += alike;
                        far_n += 1.0;
                    }
                }
            }
            let vote = (near / near_n) / (near / near_n + far / far_n + 1e-9);
            // Where the colours can't tell, trust the estimate.
            let sure = ((vote - 0.5).abs() * 2.0).min(1.0);
            let part = (d - lo) / gap;
            let part = part + (vote - part) * sure;
            let crisp = ((part - 0.35) / 0.3).clamp(0.0, 1.0);
            let part = part + (crisp - part) * ((gap - CLIFF) / CLIFF).clamp(0.0, 1.0);
            *o = lo + gap * part;
        }
    });
    // Remove single stray pixels that voted against all their neighbours.
    let before = sharp.clone();
    for_rows(&mut sharp.v, before.w, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let mut near = [0.0f32; 9];
            for (k, n) in near.iter_mut().enumerate() {
                let i = (x + k % 3).saturating_sub(1).min(before.w - 1);
                let j = (y + k / 3).saturating_sub(1).min(before.h - 1);
                *n = before.at(i, j);
            }
            near.sort_by(f32::total_cmp);
            *o = near[4];
        }
    });
    sharp
}

/// The depth given to the farthest thing that isn't sky.
const HORIZON: f32 = 0.04;

/// Tells sky from distant hills, which look equally far away. Sky is whatever can be reached
/// from the top edge without its colour changing suddenly. It gets depth 0, the rest more.
fn mark_sky(color: &RgbImage, mut depth: Plane) -> Plane {
    const FAR: f32 = 0.09;
    /// Largest change from one pixel to the next, and from the sky passed through lately.
    const STEP: f32 = 7.0;
    const DRIFT: f32 = 20.0;
    let (w, h) = (depth.w, depth.h);
    let calm = image::imageops::blur(color, 0.8); // Grain is not an outline.
    let pixel = |i: usize| calm.get_pixel((i % w) as u32, (i / w) as u32).0.map(f32::from);
    let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max);
    let mut sky = Plane { w, h, v: vec![0.0; w * h] };
    let mut edge: VecDeque<(usize, [f32; 3])> = (0..w).filter(|i| depth.v[*i] < FAR).map(|i| (i, pixel(i))).collect();
    edge.iter().for_each(|(i, _)| sky.v[*i] = 1.0);
    while let Some((i, lately)) = edge.pop_front() {
        let (x, y, here) = (i % w, i / w, pixel(i));
        let around = [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), (y > 0).then(|| i - w), (y + 1 < h).then_some(i + w)];
        for n in around.into_iter().flatten() {
            let next = pixel(n);
            if sky.v[n] == 0.0 && depth.v[n] < FAR && apart(here, next) <= STEP && apart(lately, next) <= DRIFT {
                sky.v[n] = 1.0;
                edge.push_back((n, std::array::from_fn(|k| lately[k] + (next[k] - lately[k]) * 0.08)));
            }
        }
    }
    // Take in stars and birds, then step back a little from every outline.
    let sky = sky.highest(4).lowest(7);
    for (d, s) in depth.v.iter_mut().zip(&sky.v) {
        *d = if *s > 0.5 { 0.0 } else { HORIZON + (1.0 - HORIZON) * *d };
    }
    depth
}

/// Continues the surroundings of every near thing inwards across its edge, as far as the view
/// can ever reveal. Each spot borrows from just beyond the closest edges, mirrored, so a roof
/// uncovers more of the trees next to it and a tree uncovers more of the sky.
fn paint_out(color: &RgbImage, depth: &Plane) -> RgbaImage {
    const WAYS: usize = 24;
    let (w, h) = (depth.w, depth.h);
    let reach = ((w.max(h) as f32 * REACH) as usize).max(2);
    let far = depth.lowest(reach);
    let ways: [(f32, f32); WAYS] = std::array::from_fn(|i| {
        let (y, x) = (i as f32 / WAYS as f32 * std::f32::consts::TAU).sin_cos();
        (x, y)
    });
    let linear: [f32; 256] = std::array::from_fn(|c| (c as f32 / 255.0).powf(2.2));
    let pixel = |x: usize, y: usize| color.get_pixel(x as u32, y as u32).0;

    let mut pixels = vec![[0u8; 4]; w * h];
    for_rows(&mut pixels, w, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let here = depth.at(x, y);
            let [r, g, b] = pixel(x, y);
            *o = [r, g, b, (here * 255.0 + 0.5) as u8];
            if here - far.at(x, y) <= CLIFF {
                continue;
            }
            let beyond = |way: (f32, f32), far: f32| {
                let (i, j) = ((x as f32 + way.0 * far).round(), (y as f32 + way.1 * far).round());
                let inside = i >= 0.0 && j >= 0.0 && i < w as f32 && j < h as f32;
                (inside && depth.at(i as usize, j as usize) < here - CLIFF).then_some((i as usize, j as usize))
            };
            let (mut sum, mut total, mut closest) = ([0.0f32; 4], 0.0f32, f32::MAX);
            let mut open = [true; WAYS];
            for step in 1..=reach {
                let step = step as f32;
                if step > closest * 1.7 + 1.0 {
                    break; // Everything from here on would hardly count.
                }
                for (way, open) in ways.iter().zip(&mut open) {
                    if !*open || beyond(*way, step).is_none() {
                        continue;
                    }
                    *open = false;
                    closest = closest.min(step);
                    // The first pixel or two past an edge still carry some of its colour.
                    let Some((i, j)) = beyond(*way, step * 2.0 + 1.0).or_else(|| beyond(*way, step + 2.0)) else { continue };
                    let weight = 1.0 / (step * step * step);
                    let c = pixel(i, j);
                    for k in 0..3 {
                        sum[k] += linear[c[k] as usize] * weight;
                    }
                    sum[3] += depth.at(i, j) * weight;
                    total += weight;
                }
            }
            if total > 0.0 {
                let c = |k: usize| ((sum[k] / total).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
                *o = [c(0), c(1), c(2), (sum[3] / total * 255.0 + 0.5) as u8];
            }
        }
    });
    // Neighbours often borrow from different places. Blend them so the seams don't show.
    let mut soft = pixels.clone();
    for_rows(&mut soft, w, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let own = pixels[y * w + x][3] as i32;
            if depth.at(x, y) - own as f32 / 255.0 <= CLIFF * 0.5 {
                continue; // Not filled in.
            }
            let (mut sum, mut n) = ([0u32; 4], 0);
            for j in y.saturating_sub(3)..(y + 4).min(h) {
                for i in x.saturating_sub(3)..(x + 4).min(w) {
                    let p = pixels[j * w + i];
                    if (p[3] as i32 - own).abs() < 30 {
                        (0..4).for_each(|k| sum[k] += p[k] as u32);
                        n += 1;
                    }
                }
            }
            *o = sum.map(|v| ((v + n / 2) / n) as u8);
        }
    });
    RgbaImage::from_raw(w as u32, h as u32, soft.into_flattened()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A red post standing in front of a green field, with a depth map that is far too blurry.
    fn post() -> (RgbImage, DepthImage) {
        let picture = RgbImage::from_fn(640, 360, |x, _| if (300..340).contains(&x) { Rgb([200, 30, 30]) } else { Rgb([40, 160, 60]) });
        let depth = DepthImage::from_fn(160, 90, |x, _| {
            let off = (x as f32 * 4.0 + 2.0 - 320.0).abs();
            Luma([(((32.0 - off) / 24.0).clamp(0.0, 1.0) * 60_000.0) as u16])
        });
        (picture, depth)
    }

    #[test]
    fn depth_edges_move_onto_the_pictures_edges() {
        let (picture, depth) = post();
        let layers = split(&picture, &depth);
        let d = |x: u32| layers.depth.get_pixel(x, 180)[0];
        assert!(d(305) > 50_000 && d(334) > 50_000, "{} {}", d(305), d(334));
        assert!(d(294) < 8_000 && d(346) < 8_000, "{} {}", d(294), d(346));
    }

    #[test]
    fn near_things_are_painted_out() {
        let (picture, depth) = post();
        let layers = split(&picture, &depth);
        for x in [298, 302, 312, 338, 341] {
            let p = layers.behind.get_pixel(x, 180);
            assert!(p[1] > 130 && p[0] < 70, "red is left at {x}: {p:?}");
            assert!(p[3] < 40, "still near at {x}: {p:?}");
        }
    }

    #[test]
    fn distant_hills_are_not_sky() {
        // Stars above a hill that is just as far away, with a haze that brightens towards it.
        let hill = |x: u32| 100 + x / 10;
        let picture = RgbImage::from_fn(640, 360, |x, y| match () {
            _ if y > hill(x) => Rgb([70, 60, 80]),
            _ if x % 50 == 7 && y % 40 == 9 => Rgb([255, 255, 255]),
            _ => Rgb([20, 30, 60 + (y / 2) as u8]),
        });
        let layers = split(&picture, &DepthImage::from_fn(160, 90, |_, y| Luma([if y > 70 { 30_000 } else { 0 }])));
        let d = |x: u32, y: u32| layers.depth.get_pixel(x, y)[0];
        assert!(d(300, 40) == 0 && d(57, 49) == 0 && d(600, 120) == 0);
        assert!(d(300, 140) > 2_000 && d(20, 110) > 2_000 && d(300, 350) > 20_000);
    }

    #[test]
    fn a_flat_picture_is_left_alone() {
        let picture = RgbImage::from_fn(320, 180, |x, y| Rgb([x as u8, y as u8, 90]));
        let layers = split(&picture, &DepthImage::from_pixel(70, 40, Luma([20_000])));
        for (a, b) in picture.pixels().zip(layers.behind.pixels()) {
            assert!((0..3).all(|k| a[k].abs_diff(b[k]) <= 1));
        }
    }

    #[test]
    fn tiny_and_odd_sizes_work() {
        for (w, h) in [(1, 1), (3, 1), (1, 9), (17, 5)] {
            let layers = split(&RgbImage::new(w, h), &DepthImage::new(5, 3));
            assert_eq!(layers.behind.dimensions(), (w, h));
        }
    }
}
