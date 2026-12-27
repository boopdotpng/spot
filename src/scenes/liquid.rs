// Drops of ink in the cover's colors, afloat like a lava lamp's. The bass swells them and draws
// them together, and they run into each other; a beat pushes them apart again. The cover hangs
// behind them, out of focus, and each drop is a lens on it.

use super::*;

const DROPS: usize = 19;

struct Drop {
    x: f32, // in screen heights, from the middle
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
}

#[derive(Default)]
pub struct Liquid {
    drops: Vec<Drop>,
    calm: Calm,
    bass: f32,
    beats: Beats,
    clock: f32,
    since: f32, // seconds since a beat
    field: Vec<Spot>,
    print: Print,
}

/// What a pixel is in: how deep, which way is out, and whose color.
#[derive(Clone, Copy, Default)]
struct Spot {
    f: f32,
    gx: f32,
    gy: f32,
    col: Rgb,
    sum: f32,
}

/// The depth at a lone drop's skin, given a pull that ends at `REACH` radii.
const REACH: f32 = 2.3;
const SKIN: f32 = NEAR_SKIN * NEAR_SKIN * NEAR_SKIN;
const NEAR_SKIN: f32 = 1.0 - 1.0 / (REACH * REACH);

impl Scene for Liquid {
    fn name(&self) -> &'static str {
        "liquid"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        let (w, h) = (c.w as f32, c.h as f32);
        let wide = w / h;
        self.calm.follow(m, 7.0);
        self.bass += (m.sound.bass - self.bass) * ease(5.0, dt);
        self.clock += dt * (0.30 + 0.55 * m.sound.level);
        if self.drops.is_empty() {
            for i in 0..DROPS as u32 {
                let (x, y) = home(i as usize, 0.0, wide);
                // a few big, many small
                let r = 0.04 + 0.13 * hash(i * 5 + 2).powf(1.6) + if i < 3 { 0.06 } else { 0.0 };
                self.drops.push(Drop { x, y, vx: 0.0, vy: 0.0, r });
            }
        }
        self.since += dt;
        // a flurry of beats pushes no harder than one
        let beat = if self.beats.landed(m) { std::mem::take(&mut self.since).min(0.5) * 2.0 } else { 0.0 };
        let pull = 1.0 - 0.45 * self.bass;
        for (i, d) in self.drops.iter_mut().enumerate() {
            let (hx, hy) = home(i, self.clock, wide);
            if beat > 0.0 {
                let far = d.x.hypot(d.y).max(0.05);
                // the ones already out stay in sight
                let room = (1.0 - (d.x / (wide * 0.42)).hypot(d.y / 0.40)).max(0.0);
                let push = beat * room * (0.5 + 0.9 * hash(self.beats.0 as u32 * 31 + i as u32)) * 0.9 * (0.5 + self.bass);
                d.vx += d.x / far * push * wide.min(1.6);
                d.vy += d.y / far * push;
            }
            d.vx += ((hx * pull - d.x) * 3.2 - d.vx * 2.1) * dt;
            d.vy += ((hy * pull - d.y) * 3.2 - d.vy * 2.1) * dt;
            d.x += d.vx * dt;
            d.y += d.vy * dt;
        }

        // add up every drop's pull where it reaches
        self.field.clear();
        self.field.resize(c.w * c.h, Spot::default());
        for (i, d) in self.drops.iter().enumerate() {
            let own = band(&self.calm.0, i as f32 / DROPS as f32 * 0.8);
            let r = d.r * (0.85 + 0.25 * self.bass + 0.45 * own) * h * REACH;
            let (x, y) = (w * 0.5 + d.x * h, h * 0.47 + d.y * h);
            let (r2, col) = (1.0 / (r * r).max(1.0), p.lights[i % 5]);
            for py in (y - r).max(0.0) as usize..((y + r + 1.0).max(0.0) as usize).min(c.h) {
                let dy = py as f32 + 0.5 - y;
                for px in (x - r).max(0.0) as usize..((x + r + 1.0).max(0.0) as usize).min(c.w) {
                    let dx = px as f32 + 0.5 - x;
                    let q = 1.0 - (dx * dx + dy * dy) * r2;
                    if q <= 0.0 {
                        continue;
                    }
                    let s = &mut self.field[py * c.w + px];
                    s.f += q * q * q;
                    s.gx -= q * q * dx * r2 * 6.0;
                    s.gy -= q * q * dy * r2 * 6.0;
                    // colors meet over a short distance, not a muddy long one
                    let own = q * q * q * q;
                    s.sum += own;
                    s.col = std::array::from_fn(|k| s.col[k] + col[k] * own);
                }
            }
        }

        let (field, cols) = (&self.field, c.w);
        let print = self.print.get(m, 20);
        c.fill(|x, y| {
            let s = field[y * cols + x];
            if s.f < SKIN * 0.55 {
                return p.ground;
            }
            let col = scale(s.col, 1.0 / s.sum.max(1e-6));
            let slope = s.gx.hypot(s.gy).max(1e-4);
            let inside = (s.f - SKIN) / slope; // pixels in from the skin, near enough
            let mut out = p.ground;
            if inside < 0.5 {
                // a haze of its color just outside
                out = p.lit(col, 0.22 * smooth(SKIN * 0.55, SKIN, s.f).powi(2));
            }
            if inside > -0.5 {
                // its surface's slope, as a dome's: upright at the skin, flat on top
                // where drops overlap they've become one: smooth over the lumps
                let one = 1.0 + 9.0 * (s.f - 1.0).max(0.0);
                let k = h * 0.085 / (s.f - SKIN).max(0.002).sqrt() / one;
                let up = 1.0 / (1.0 + (slope * k).powi(2)).sqrt();
                let (nx, ny) = (-s.gx * k * up, -s.gy * k * up);
                let lamp = nx * -0.45 + ny * -0.65 + up * 0.61;
                let skin = (1.0 - up).powi(2);
                // what's behind, bent the way the surface leans
                let seen = print.at(0.5 + (x as f32 / w - 0.5) * 0.8 - nx * 0.14, 0.5 + (y as f32 / h - 0.5) * 0.8 - ny * 0.14);
                let col = blend(seen, col, 0.42 + 0.4 * skin);
                let mut lit = p.lit(col, 0.72 + 0.22 * lamp + 0.5 * skin);
                let shine = lamp.max(0.0).powi(4).powi(5) * 0.75 + (-lamp - 0.25).max(0.0) * 0.5;
                lit = blend(lit, blend(col, [1.0; 3], 0.8), shine.clamp(0.0, 0.85));
                out = blend(out, lit, (inside + 0.5).min(1.0));
            }
            out
        });
    }
}

/// Where drop `i` drifts to: its own slow loop, spread over the screen's shape.
fn home(i: usize, t: f32, wide: f32) -> (f32, f32) {
    let k = |n: u32| hash(i as u32 * 7 + n);
    let loose = 0.25 + 0.75 * k(3);
    let x = (t * (0.35 + 0.4 * k(0)) + k(1) * TAU).sin() * loose * wide * 0.40;
    let y = (t * (0.45 + 0.5 * k(2)) + k(4) * TAU).cos() * loose * 0.36;
    (x, y)
}
