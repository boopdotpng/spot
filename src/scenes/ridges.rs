// The last few seconds of sound as a mountain range, after the pulsar on Unknown Pleasures: each
// line is the spectrum at a moment, bass in the middle, standing in front of the one before it.
// Now is at the front, and slides away to the back.

use super::*;
use std::collections::VecDeque;

const ROWS: usize = 34;
/// Points along a line.
const POINTS: usize = 128;

pub struct Ridges {
    rows: VecDeque<[f32; POINTS]>, // the newest first, still being drawn
    ahead: f32,                    // how far the newest has slid, in rows
    born: u32,                     // rows ever, for each one's own roughness
    pace: f32,
    calm: Calm,
    top: Vec<f32>, // how high each column is filled, front to back
}

impl Default for Ridges {
    fn default() -> Self {
        let mut r = Ridges { rows: VecDeque::new(), ahead: 0.0, born: 0, pace: 1.0, calm: Calm::default(), top: vec![] };
        // some land to start with, not an empty screen
        for _ in 0..ROWS {
            r.rows.push_front(r.shape());
            r.born += 1;
        }
        r
    }
}

impl Ridges {
    /// The sound now as a line, each point 0..1 or so.
    fn shape(&self) -> [f32; POINTS] {
        let n = self.born as f32;
        // the peak wanders, or it'd be a pillar
        let sway = (noise(n * 0.07, 3.0) - 0.5) * 0.22;
        std::array::from_fn(|i| {
            let x = i as f32 / (POINTS - 1) as f32 * 2.0 - 1.0 - sway;
            let side = if x < 0.0 { 11.0 } else { 47.0 };
            // the two sides aren't mirrors: one's stretched
            let hill = band(&self.calm.0, x.abs() * if x < 0.0 { 1.3 } else { 0.98 });
            let rough = 0.35 + 1.1 * noise(x * 15.0 + side, n * 0.45 + side);
            let fall = (-(x * 1.75).powi(4)).exp();
            let idle = 0.10 * noise(x * 7.0 + 90.0, n * 0.16) + 0.05 * noise(x * 26.0, n * 0.6);
            (hill.powf(1.35) * rough * (0.95 - 0.25 * x.abs()) + idle) * fall + 0.008 * noise(x * 60.0, n)
        })
    }
}

impl Scene for Ridges {
    fn name(&self) -> &'static str {
        "ridges"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        self.calm.follow(m, 22.0);
        self.pace += (if m.playing { 1.0 } else { 0.12 } - self.pace) * ease(2.0, dt);
        self.ahead += dt * 6.5 * self.pace;
        while self.ahead >= 1.0 {
            self.ahead -= 1.0;
            self.born += 1;
            self.rows.push_front([0.0; POINTS]);
            self.rows.truncate(ROWS);
        }
        let now = self.shape();
        // it grows into its place rather than appearing there
        let k = ease(18.0, dt);
        self.rows[0].iter_mut().zip(now).for_each(|(a, b)| *a += (b - *a) * k);

        c.clear();
        let (w, h) = (c.w as f32, c.h as f32);
        let (far, near) = (h * 0.23, h * 0.94);
        self.top.clear();
        self.top.resize(c.w, h);
        for (i, row) in self.rows.iter().enumerate() {
            let depth = (i as f32 + self.ahead) / (ROWS - 1) as f32;
            if depth > 1.0 {
                break;
            }
            // the last is as near the first as it can be and still look deep
            let size = 1.0 / (1.0 + depth * 1.5);
            let base = far + (near - far) * (size - 0.4) / 0.6;
            let half = w * 0.56 * size;
            let tall = h * 0.50 * size;
            let show = smooth(0.0, 0.02, depth) * (1.0 - smooth(0.75, 1.0, depth) * 0.85);
            let at = |x: f32| {
                let u = ((x - w / 2.0) / half * 0.5 + 0.5) * (POINTS - 1) as f32;
                if u < 0.0 || u > (POINTS - 1) as f32 {
                    return None;
                }
                let j = (u as usize).min(POINTS - 2);
                Some(row[j] + (row[j + 1] - row[j]) * smooth(0.0, 1.0, u - j as f32))
            };
            for (x, top) in self.top.iter_mut().enumerate() {
                let Some(v) = at(x as f32 + 0.5) else { continue };
                let next = at(x as f32 + 1.5).unwrap_or(v);
                let (y, to) = (base - v * tall, base - next * tall);
                // where the line crosses this column, a pixel thick or as tall as its climb
                let (hi, lo) = (y.min(to) - 0.35 - 0.4 * size, y.max(to) + 0.35 + 0.4 * size);
                let front = *top;
                if hi >= front {
                    continue;
                }
                let u = (x as f32 / w - 0.5) / size + 0.5;
                let col = p.ramp(0.02 + depth * 0.55 + (u - 0.5).abs() * 0.22);
                let line = show * (0.62 + 1.1 * v.min(0.8));
                for py in hi.floor().max(0.0) as i32..front.min(h).ceil() as i32 {
                    let (t, b) = (py as f32, py as f32 + 1.0);
                    let on = (b.min(lo).min(front) - t.max(hi)).clamp(0.0, 1.0);
                    // the slope beneath catches a little of its light
                    let under = if t > hi { 0.26 * show * (1.0 - (t - hi) / (tall * 0.55)).max(0.0) * v.min(1.0).sqrt() } else { 0.0 };
                    let a = under + (line - under) * on;
                    if a > 0.01 {
                        let lit = p.lit(col, a);
                        c.set(x as i32, py, lit);
                    }
                }
                *top = hi.min(front);
            }
        }
    }
}
