// Northern lights over a lake. Each curtain is a ribbon seen edge on, folding back over itself:
// it's bright where it folds, since there's more of it to look through. Along its length are the
// bands, each lifting its own stretch of rays. Stars behind, hills in front, and the water below
// gives it all back, broken up.

use super::*;

#[derive(Default)]
pub struct Aurora {
    calm: Calm,
    drift: f32,         // the curtains' own clock: slower when it's quiet
    sky: Vec<[f32; 4]>, // light added up, and how much of it
    beats: Beats,
    meteor: Option<(f32, f32, f32)>, // age, and where it starts
}

/// How its light falls off up a ray: sharp at the foot, long at the top.
const FALL: usize = 64;

impl Scene for Aurora {
    fn name(&self) -> &'static str {
        "aurora"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        self.calm.follow(m, 4.0);
        self.drift += dt * (0.35 + 0.9 * m.sound.level);
        let (w, h) = (c.w as f32, c.h as f32);
        let shore = ((h * 0.76) as usize).clamp(1, c.h);
        self.sky.clear();
        self.sky.resize(c.w * shore, [0.0; 4]);
        for i in 0..3 {
            self.curtain(p, i, w, h, shore);
        }
        if self.beats.landed(m) && self.beats.0 % 24 == 5 {
            self.meteor = Some((0.0, 0.15 + 0.6 * hash(self.beats.0 as u32), 0.05 + 0.2 * hash(self.beats.0 as u32 + 1)));
        }

        let (t, sky) = (m.t, &self.sky);
        let lit = |[r, g, b, a]: [f32; 4], dim: f32| {
            if a < 0.004 {
                return p.ground;
            }
            let k = (1.0 - (-a * 1.5).exp()) * dim;
            let col = [r / a, g / a, b / a];
            // the thickest folds go a little past their color
            let hot = blend(col, p.glare(), smooth(1.1, 3.2, a) * 0.35);
            blend(p.ground, hot, (k - 0.012).max(0.0))
        };
        // hills, a little of them below the shore line in the water
        let hill = |x: f32| h * (0.012 + 0.15 * noise(x / h * 1.7 + 5.0, 0.5).powi(2) + 0.035 * noise(x / h * 7.0, 7.5) * noise(x / h * 1.7 + 5.0, 0.5));
        let land = if p.light { blend(p.ground, p.ink, 0.22) } else { scale(p.ground, 0.45) };
        let hills: Vec<f32> = (0..c.w).map(|x| hill(x as f32)).collect();
        let last = (c.w - 1) as f32;
        c.fill(|x, y| {
            if y < shore {
                if (shore - y) as f32 <= hills[x] {
                    return land;
                }
                return lit(sky[y * (sky.len() / shore) + x], 0.95);
            }
            // the water: what's as far above the shore, squashed, and shaken more the nearer it is
            let deep = (y - shore) as f32 + 0.5;
            let near = deep / (h - shore as f32).max(1.0);
            let up = deep * 2.1;
            let wave = noise(x as f32 / h * 5.0 + t * 0.10, deep / h * 70.0 / (0.6 + near) - t * 1.1) - 0.5;
            let sx = (x as f32 + wave * h * 0.10 * (0.25 + near)).clamp(0.0, last) as usize;
            let up = up + wave * h * 0.10;
            if up <= hills[sx] * 0.9 {
                return land;
            }
            let sy = shore as f32 - up;
            if sy < 0.0 {
                return p.ground;
            }
            let row = sy as usize * (sky.len() / shore);
            lit(sky[row + sx], 0.55 * (1.0 - 0.6 * near) * (1.0 + 0.9 * wave))
        });
        self.stars(c, m, shore, &hills);
    }
}

impl Aurora {
    /// Ribbon `i`, sampled along its length, each sample a ray up into the sky.
    fn curtain(&mut self, p: &Palette, i: usize, w: f32, h: f32, shore: usize) {
        let (t, n) = (self.drift, i as f32);
        let fall: [f32; FALL] = std::array::from_fn(|k| {
            let u = k as f32 / FALL as f32;
            (u * 14.0).min(1.0) * ((-u * 3.4).exp() - 0.033)
        });
        let (foot, crown) = (p.lights[i % 5], p.lights[(i + 2) % 5]);
        let samples = (w * 3.2) as usize;
        let each = 1.3 * w / samples as f32;
        let cols = w as usize;
        let wide = w / h; // folds keep their size on any shape of screen
        for s in 0..samples {
            let s = s as f32 / samples as f32;
            let q = s * wide * 1.3;
            let fold = 0.16 * (q * 2.3 + t * 0.21 + n * 2.1).sin() + 0.085 * (q * 6.1 - t * 0.33 + n * 4.0).sin() + 0.030 * (q * 14.3 + t * 0.52 + n).sin();
            let x = (s * 1.3 - 0.15) * w + fold * h * 0.95;
            if x < 0.0 || x >= w - 1.0 {
                continue;
            }
            let sway = 0.085 * (q * 1.7 - t * 0.17 + n * 1.3).sin() + 0.04 * (q * 6.1 - t * 0.33 + n * 4.0).cos() + 0.018 * (q * 14.3 + t * 0.52 + n).cos();
            let base = h * (0.62 - 0.135 * n + sway);
            // this stretch's band; each curtain reads them from a different place
            let b = band(&self.calm.0, (0.03 + s * 0.9 + n * 0.31).fract());
            let ray = noise(q * 26.0 + n * 50.0, t * 0.8) * 0.65 + noise(q * 70.0 - n * 9.0, t * 1.3) * 0.35;
            let patch = smooth(0.15, 0.75, noise(q * 1.1 - t * 0.12 + n * 17.0, t * 0.10 + n * 5.0));
            let glow = each * 2.6 * (0.16 + 0.95 * b.sqrt()) * (0.25 + 1.5 * ray * ray) * (0.18 + 0.82 * patch) * (1.0 - 0.25 * n);
            if glow < 0.003 {
                continue;
            }
            let tall = (h * (0.26 + 0.46 * b) * (0.65 + 0.7 * ray)).max(2.0);
            let from = (base - tall).max(0.0) as usize;
            for y in from..((base + 0.5).max(0.0) as usize).min(shore) {
                let u = (base - y as f32) / tall;
                let k = glow * fall[((u * FALL as f32) as usize).min(FALL - 1)];
                let mix = (u * 1.7).min(1.0);
                // shared by the two columns it's between, or the rays comb
                for (col, k) in [(x as usize, k * (1.0 - x.fract())), (x as usize + 1, k * x.fract())] {
                    let cell = &mut self.sky[y * cols + col];
                    for ch in 0..3 {
                        cell[ch] += k * (foot[ch] + (crown[ch] - foot[ch]) * mix);
                    }
                    cell[3] += k;
                }
            }
        }
    }

    fn stars(&mut self, c: &mut Canvas, m: &Moment, shore: usize, hills: &[f32]) {
        let (w, h, ink) = (c.w as f32, c.h as f32, m.palette.ink);
        for i in 0..(w * h / 420.0) as u32 {
            let (x, y) = (hash(i * 3) * w, hash(i * 3 + 1).powf(1.4) * shore as f32);
            if shore as f32 - y <= hills[(x as usize).min(hills.len() - 1)] + 2.0 {
                continue;
            }
            let own = hash(i * 3 + 2);
            let twinkle = 0.75 + 0.25 * (m.t * (0.6 + own * 1.7) + own * 40.0).sin();
            c.over(x as i32, y as i32, ink, own.powi(3) * 0.75 * twinkle + 0.05);
        }
        if let Some((age, x, y)) = &mut self.meteor {
            *age += step(m);
            let (head, tail) = (*age * 1.1, (*age * 1.1 - 0.22).max(0.0));
            let at = |d: f32| (*x * w + d * h * 0.9, *y * h + d * h * 0.35);
            for k in 0..12 {
                let (a, b) = (k as f32 / 12.0, (k + 1) as f32 / 12.0);
                let d = |f: f32| tail + (head - tail) * f;
                c.line(at(d(a)), at(d(b)), ink, a * 0.8 * (1.0 - *age / 0.9).max(0.0));
            }
            if *age > 0.9 {
                self.meteor = None;
            }
        }
    }
}
