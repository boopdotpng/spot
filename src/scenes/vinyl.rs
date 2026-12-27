// The cover pressed into a picture disc, turning at 33⅓. The light on it holds still, as a lamp's
// would, and the grooves under it shimmer with the bands: bass at the rim, treble by the label.
// The arm tracks in with the song, the rim throws the cover's colors on what's around it, and
// beats ripple out from it.

use super::*;

const RPM: f32 = 100.0 / 3.0;

#[derive(Default)]
pub struct Vinyl {
    turn: f32,
    speed: f32, // radians a second
    arm: Option<f32>, // how far in the needle is, 0..1
    lift: f32,  // the needle off the record, while paused
    calm: Calm,
    glow: f32,
    beats: Beats,
    ripples: Vec<(f32, usize)>, // age, and which light
    print: Print,
}

impl Scene for Vinyl {
    fn name(&self) -> &'static str {
        "vinyl"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        let (w, h) = (c.w as f32, c.h as f32);
        self.calm.follow(m, 14.0);
        let full = if m.playing { TAU * RPM / 60.0 } else { 0.0 };
        self.speed += (full - self.speed) * ease(if m.playing { 2.5 } else { 1.3 }, dt);
        self.turn = (self.turn + self.speed * dt) % TAU;
        self.lift += (if m.playing { 0.0 } else { 1.0 } - self.lift) * ease(5.0, dt);
        self.glow += (m.sound.bass - self.glow) * ease(6.0, dt);
        let arm = self.arm.get_or_insert(m.progress);
        *arm += (m.progress.clamp(0.0, 1.0) - *arm) * ease(3.0, dt);
        let arm = *arm;
        // busy drums don't get a ring each: they'd run together
        if self.beats.landed(m) && self.ripples.last().is_none_or(|r| r.0 > 0.3) {
            self.ripples.push((0.0, self.beats.0 as usize % 3));
        }
        self.ripples.retain_mut(|r| {
            r.0 += dt;
            r.0 < 1.8
        });

        let r = (h * 0.455).min(w * 0.3);
        let (cx, cy) = ((w * 0.63).max(r + 1.0), h * 0.5);
        let disc = self.print.get(m, (r * 2.0) as usize);
        let (sin, cos) = self.turn.sin_cos();
        // where a place on the screen is in the picture
        let pic = |dx: f32, dy: f32| disc.at(0.5 + (dx * cos + dy * sin) / (2.0 * r), 0.5 + (dy * cos - dx * sin) / (2.0 * r));
        let (ls, lc) = (-0.62f32).sin_cos();
        let calm = &self.calm.0;
        let ripples: Vec<(f32, f32, Rgb)> =
            self.ripples.iter().map(|&(age, i)| (r * (1.0 + 1.1 * age.powf(0.8)), 0.55 * (1.0 - age / 1.8).powi(2), p.lights[i])).collect();
        let (px, glare) = (1.0 / r, p.glare());

        c.fill(|x, y| {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let mut out = p.ground;
            if d > r - 1.0 {
                // the light the rim throws: the color of the nearest bit of it
                let far = (d - r).max(0.0) * px;
                let a = (0.45 + 0.35 * self.glow) * (-far * 4.0).exp();
                if a > 0.012 {
                    let k = r * 0.9 / d;
                    out = blend(out, pic(dx * k, dy * k), a - 0.012);
                }
                for &(at, a, col) in &ripples {
                    let off = 1.0 - (d - at).abs() / (1.0 + r * 0.012);
                    if off > 0.0 {
                        out = blend(out, col, a * off);
                    }
                }
            }
            if d < r + 0.5 {
                let u = d * px;
                let loud = band(calm, 1.0 - (u - 0.3) / 0.7);
                let mut col = pic(dx, dy);
                if u > 0.31 {
                    // grooves, a pixel and a half apart, some cut deeper than others
                    let groove = hash((d / 1.5) as u32);
                    col = scale(col, 0.90 - 0.22 * groove * (0.4 + loud));
                    // two songs' gaps
                    if (u - 0.52).abs() < 0.007 || (u - 0.78).abs() < 0.007 {
                        col = scale(col, 0.6);
                    }
                    // the lamp's sheen: a bow tie, as fine grooves spread it, wider where it's loud
                    let along = (dx * lc + dy * ls) / d;
                    let across = (dx * ls - dy * lc) / d;
                    let tight = |c: f32, k: f32| (1.0 + (c * c - 1.0) * k).max(0.0).powi(2);
                    let wide = 9.0 - 6.5 * loud;
                    let sheen = tight(along, wide) * (0.16 + 0.5 * loud * (0.4 + groove)) + tight(across, wide * 2.2) * (0.05 + 0.25 * loud);
                    col = blend(col, [1.0; 3], sheen.min(0.75));
                } else if u > 0.295 {
                    col = scale(col, 0.55); // the run-out
                }
                if u > 0.975 {
                    col = blend(col, glare, 0.35); // the bead at the edge
                }
                let hole = r * 0.022 + 0.6;
                if d < hole * 2.0 {
                    col = if d < hole { p.ground } else { blend(col, glare, 0.5) };
                }
                out = blend(out, col, (r + 0.5 - d).min(1.0));
            }
            out
        });
        self.tonearm(c, p, (cx, cy, r), arm);
    }
}

impl Vinyl {
    fn tonearm(&self, c: &mut Canvas, p: &Palette, (cx, cy, r): (f32, f32, f32), arm: f32) {
        let pivot = (cx + r * 1.17, cy - r * 0.70);
        let (dx, dy) = (cx - pivot.0, cy - pivot.1);
        let (gap, long) = (dx.hypot(dy), r * 1.28);
        // the needle is where the arm's reach meets its groove; paused, it's lifted out past the rim
        let groove = r * (0.95 - 0.58 * arm + self.lift * 0.02);
        let cosine = ((gap * gap + long * long - groove * groove) / (2.0 * gap * long)).clamp(-1.0, 1.0);
        let angle = dy.atan2(dx) - cosine.acos();
        let at = |along: f32, side: f32| {
            let (s, k) = angle.sin_cos();
            (pivot.0 + k * along - s * side, pivot.1 + s * along + k * side)
        };
        let metal = blend(p.ground, p.ink, 0.82);
        let dark = if p.light { [0.25; 3] } else { [0.0; 3] };
        let thick = (r * 0.016).max(0.5);
        let mut rod = |from: f32, to: f32, wide: f32, shift: f32, col: Rgb, a: f32| {
            let n = ((to - from).abs() / 0.7).ceil().max(1.0);
            for i in 0..=n as i32 {
                let (x, y) = at(from + (to - from) * i as f32 / n, 0.0);
                c.dot(x + shift, y + shift * 1.4, wide, col, a);
            }
        };
        let high = r * (0.02 + 0.035 * self.lift);
        rod(0.0, long, thick, high, dark, 0.22); // its shadow, further off when lifted
        rod(-r * 0.30, long * 0.9, thick, 0.0, metal, 0.9);
        rod(-r * 0.30, -r * 0.17, thick * 3.4, 0.0, blend(metal, p.ground, 0.45), 1.0); // the weight
        rod(long * 0.88, long, thick * 2.3, 0.0, p.lights[0], 1.0); // the head
        let (x, y) = pivot;
        c.dot(x, y, r * 0.085, blend(p.ground, p.ink, 0.35), 1.0);
        c.dot(x, y, r * 0.045, metal, 1.0);
    }
}
