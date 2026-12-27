// The Stage's scenes: what fills the screen behind the song, moved by its sound and lit by its
// cover. Each is a file here and an entry in `all`, in the order the keys go through them.

mod aurora;
#[cfg(test)]
mod gallery;
mod liquid;
mod mosaic;
mod ridges;
mod scope;
mod vinyl;
mod warp;

use crate::{canvas::{Canvas, Rgb, blend, scale}, tap::{BANDS, Sound}};
use std::f32::consts::TAU;

/// The cover as pixels, for scenes that draw it.
pub struct Cover {
    pub side: usize,
    pub px: Vec<Rgb>,
}

impl Cover {
    /// Its color at `u`, `v` (0..1 across and down), blended between pixels.
    pub fn at(&self, u: f32, v: f32) -> Rgb {
        let last = self.side - 1;
        let (x, y) = (u.clamp(0.0, 1.0) * last as f32, v.clamp(0.0, 1.0) * last as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(last), (y0 + 1).min(last));
        let p = |x: usize, y: usize| self.px[y * self.side + x];
        blend(blend(p(x0, y0), p(x1, y0), x.fract()), blend(p(x0, y1), p(x1, y1), x.fract()), y.fract())
    }
}

/// The colors to draw in: from the cover, already readable on the ground.
#[derive(Clone, Copy)]
pub struct Palette {
    pub ground: Rgb,      // the terminal's background
    pub lights: [Rgb; 5], // most prominent first; the first is the accent
    pub ink: Rgb,         // text: the ground's opposite
    pub light: bool,      // the ground is light
}

impl Palette {
    /// The lights as one gradient, `t` 0..1 (wrapping past either end).
    pub fn ramp(&self, t: f32) -> Rgb {
        let x = t.rem_euclid(1.0) * 5.0;
        let i = x as usize % 5;
        blend(self.lights[i], self.lights[(i + 1) % 5], x.fract())
    }

    /// `c` lit by `a`: 0 is the ground, 1 the color itself, and past that it goes on to a glare,
    /// which is white on a dark ground. On a light one white is no light at all, so it deepens.
    fn lit(&self, c: Rgb, a: f32) -> Rgb {
        if a <= 1.0 {
            return blend(self.ground, c, a.max(0.0));
        }
        blend(c, self.glare(), (a - 1.0).min(1.0))
    }

    fn glare(&self) -> Rgb {
        if self.light { self.ink } else { [1.0; 3] }
    }
}

/// One frame's worth of what a scene may draw from.
pub struct Moment<'a> {
    pub sound: &'a Sound,
    pub palette: &'a Palette,
    pub cover: Option<&'a Cover>,
    pub t: f32,        // seconds since the scene started, for motion
    pub dt: f32,       // since the last frame
    pub progress: f32, // through the song, 0..1
    pub playing: bool,
}

pub trait Scene {
    fn name(&self) -> &'static str;
    /// Draw a whole frame. The canvas still holds the last one (fade it for trails, clear it
    /// otherwise), and is new and empty when the terminal is resized.
    fn draw(&mut self, c: &mut Canvas, m: &Moment);
}

pub fn all() -> Vec<Box<dyn Scene>> {
    vec![
        Box::new(vinyl::Vinyl::default()),
        Box::new(ridges::Ridges::default()),
        Box::new(aurora::Aurora::default()),
        Box::new(warp::Warp::default()),
        Box::new(scope::Scope::default()),
        Box::new(liquid::Liquid::default()),
        Box::new(mosaic::Mosaic::default()),
    ]
}

/// How much of the way to its target something `rate` a second quick goes in `dt`: the same
/// motion at any frame rate.
fn ease(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// The frame's time, for motion: a stall is a pause, not a leap.
fn step(m: &Moment) -> f32 {
    m.dt.clamp(0.0, 0.1)
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number 0..1 for `n`, always the same one.
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    ((x ^ (x >> 16)) >> 8) as f32 / (1 << 24) as f32
}

/// Smooth noise over a plane, 0..1, with bumps about 1 across.
fn noise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let at = |dx: i32, dy: i32| {
        hash((fx as i32).wrapping_add(dx).wrapping_mul(7919).wrapping_add((fy as i32).wrapping_add(dy).wrapping_mul(104_729)) as u32)
    };
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (s(x - fx), s(y - fy));
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * u;
    let low = at(0, 1) + (at(1, 1) - at(0, 1)) * u;
    top + (low - top) * v
}

/// The bands at 0..1 along them, read between two.
fn band(bands: &[f32; BANDS], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) * (BANDS - 1) as f32;
    let i = (x as usize).min(BANDS - 2);
    bands[i] + (bands[i + 1] - bands[i]) * (x - i as f32)
}

/// Bands followed at a scene's own pace.
struct Calm([f32; BANDS]);

impl Default for Calm {
    fn default() -> Self {
        Calm([0.0; BANDS])
    }
}

impl Calm {
    fn follow(&mut self, m: &Moment, rate: f32) {
        let k = ease(rate, step(m));
        for (b, to) in self.0.iter_mut().zip(m.sound.bands) {
            *b += (to - *b) * k;
        }
    }
}

/// Notices beats landing.
#[derive(Default)]
struct Beats(u64);

impl Beats {
    fn landed(&mut self, m: &Moment) -> bool {
        std::mem::replace(&mut self.0, m.sound.beats) != m.sound.beats && m.playing
    }
}

/// The cover at the size it's drawn, so its detail doesn't sparkle as it moves. Without a cover,
/// a picture made of the lights.
#[derive(Default)]
struct Print {
    of: Vec<Rgb>, // enough of what it was made from to notice a new song
    pic: Option<Cover>,
}

impl Print {
    fn get(&mut self, m: &Moment, side: usize) -> &Cover {
        let side = side.clamp(2, 512);
        let mark: Vec<Rgb> = match m.cover {
            Some(c) if !c.px.is_empty() => (0..64).map(|i| c.px[(i * 2 + 1) * c.px.len() / 128]).collect(),
            _ => m.palette.lights.to_vec(),
        };
        if self.pic.as_ref().is_none_or(|p| p.side != side) || self.of != mark {
            self.of = mark;
            self.pic = Some(match m.cover {
                Some(c) if !c.px.is_empty() => shrunk(c, side),
                _ => painted(m.palette, side),
            });
        }
        self.pic.as_ref().expect("just made")
    }
}

/// Each pixel the average of those it covers.
fn shrunk(c: &Cover, side: usize) -> Cover {
    let span = |i: usize| {
        let from = i * c.side / side;
        from..((i + 1) * c.side / side).max(from + 1)
    };
    let px = (0..side * side).map(|i| {
        let (mut sum, mut n) = ([0.0; 3], 0.0);
        for y in span(i / side) {
            for x in span(i % side) {
                let p = c.px[y * c.side + x];
                sum = std::array::from_fn(|k| sum[k] + p[k]);
                n += 1.0;
            }
        }
        scale(sum, 1.0 / n)
    });
    Cover { side, px: px.collect() }
}

fn painted(p: &Palette, side: usize) -> Cover {
    let px = (0..side * side).map(|i| {
        let (x, y) = ((i % side) as f32 / side as f32, (i / side) as f32 / side as f32);
        let swirl = noise(x * 2.5, y * 2.5) + 0.5 * noise(x * 5.0 + 9.0, y * 5.0);
        p.lit(p.ramp(swirl * 0.9 + y * 0.2), 0.45 + 0.55 * noise(x * 3.0 + 40.0, y * 3.0 + swirl))
    });
    Cover { side, px: px.collect() }
}
