// A hi-fi's vectorscope: a beam steered by the sound itself, drawing on phosphor that flares in
// one light and cools slowly through others. A second beam mirrors it in another light. Left against right alone is a flat line for most
// music, which is nearly mono, so the beam is also steered by the sound a moment ago: tones open
// into loops, chords into knots, and stereo spreads them wide.

use super::*;

#[derive(Default)]
pub struct Scope {
    size: (usize, usize),
    flare: [Vec<f32>; 2], // where each beam just was
    glow: Vec<f32>,
    gain: f32,
    idle: f32,
    kick: f32,
}

/// How long ago "a moment ago" is, in points of the wave.
const AGO: usize = 34;

impl Scene for Scope {
    fn name(&self) -> &'static str {
        "scope"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        let (w, h) = (c.w as f32, c.h as f32);
        if self.size != (c.w, c.h) {
            self.size = (c.w, c.h);
            self.flare = [vec![0.0; c.w * c.h], vec![0.0; c.w * c.h]];
            self.glow = vec![0.0; c.w * c.h];
        }
        let (quick, slow) = ((-dt * 11.0).exp(), (-dt * (2.6 - 1.7 * self.idle)).exp());
        self.flare.iter_mut().flatten().for_each(|v| *v *= quick);
        self.glow.iter_mut().for_each(|v| *v *= slow);

        let wave = &m.sound.wave;
        let loud = wave.iter().fold(0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
        let quiet = if loud < 0.04 { 1.0 } else { 0.0 };
        self.idle += (quiet - self.idle) * ease(2.0, dt);
        // turned up by its loudness, not its peaks: one kick would leave the rest a knot in the middle
        let usual = (wave.iter().map(|&(l, r)| (l + r).powi(2) * 0.25).sum::<f32>() / wave.len().max(1) as f32).sqrt();
        let gain = 0.75 / (0.16 + usual);
        self.gain += (gain - self.gain) * ease(4.0, dt);
        self.kick = self.kick.max(m.sound.beat) * (-dt * 3.0).exp();

        let (cx, cy) = (w * 0.5, h * 0.48);
        let reach = h * 0.40 * (1.0 + 0.10 * self.kick);
        let wide = (w / h).clamp(0.8, 1.9);
        let turn = (m.t * 0.13).sin() * 0.35;
        let (ts, tc) = turn.sin_cos();
        let place = |x: f32, y: f32| {
            let (x, y) = (x * tc - y * ts, x * ts + y * tc);
            (cx + reach * wide * x, cy - reach * y)
        };
        let mut path: Vec<(f32, f32)> = vec![];
        if wave.len() > AGO + 8 && self.idle < 0.95 {
            for i in AGO + 2..wave.len() - 2 {
                // hiss is only fuzz on the line: average it out
                let soften = |i: usize, f: fn((f32, f32)) -> f32| (i - 2..=i + 2).map(|j| f(wave[j])).sum::<f32>() / 5.0;
                let mid = |i: usize| soften(i, |(l, r)| (l + r) * 0.5);
                let side = soften(i, |(l, r)| (l - r) * 0.9);
                let k = self.gain * (1.0 - self.idle);
                // the ends run in to rest, so the figure isn't cut
                let ends = smooth(0.0, 30.0, (i - AGO) as f32) * smooth(0.0, 30.0, (wave.len() - 1 - i) as f32);
                let soft = |v: f32| v / (1.0 + v * v * 0.8).sqrt();
                path.push(place(soft((mid(i - AGO) * 0.85 + side) * k) * ends, soft(mid(i) * k) * ends));
            }
            self.trace(&path, 1.0 - self.idle, dt);
        }
        if self.idle > 0.03 {
            // nothing to draw: the beam idles round a slow figure
            path = (0..=60).map(|i| {
                let t = m.t * 1.4 - dt * 1.4 + dt * 1.4 * i as f32 / 60.0;
                place(0.42 * (t * 2.0 + m.t * 0.05).sin() * self.idle, 0.42 * (t * 3.0).sin() * self.idle)
            }).collect();
            self.trace(&path, self.idle, dt * 16.0);
        }

        // the screen's own marks: a ring and a cross, just there
        let [first, second, warm, cool, _] = p.lights;
        let ([one, two], glow, cols) = (&self.flare, &self.glow, c.w);
        c.fill(|x, y| {
            let i = y * cols + x;
            let (a, b, g) = (one[i], two[i], glow[i]);
            let f = a + b;
            if f < 0.01 && g < 0.01 {
                return p.ground;
            }
            let g = 1.0 - (-g * 1.3).exp();
            let base = p.lit(blend(cool, warm, smooth(0.15, 0.6, g)), g * 0.65);
            let hot = blend(first, second, b / f.max(1e-4));
            let f = 1.0 - (-f * 1.7).exp();
            blend(base, p.lit(hot, 1.0 + 0.55 * smooth(0.6, 1.0, f)), f)
        });
        let mark = blend(p.ground, p.ink, 0.16);
        let ticks = |c: &mut Canvas, x: f32, y: f32| {
            if (c.get((x.max(0.0) as usize).min(c.w - 1), (y.max(0.0) as usize).min(c.h - 1))) == p.ground {
                c.set(x as i32, y as i32, mark);
            }
        };
        let n = 120;
        for i in 0..n {
            let (s, k) = (i as f32 / n as f32 * TAU).sin_cos();
            let long = if i % 30 == 0 { 7 } else if i % 10 == 0 { 3 } else { 1 };
            for j in 0..long {
                let r = h * 0.46 - j as f32;
                ticks(c, cx + k * r * wide, cy + s * r);
            }
        }
    }
}

impl Scope {
    /// Run the beam along `path`, and the other along its mirror image: brighter where they're
    /// slower, as a real one is.
    fn trace(&mut self, path: &[(f32, f32)], power: f32, dt: f32) {
        let (w, h) = self.size;
        let unit = h as f32 / 160.0;
        for i in 1..path.len().max(1) {
            // rounded through its neighbors, or fast passages are all corners
            let get = |k: isize| path[(i as isize + k).clamp(0, path.len() as isize - 1) as usize];
            let (a, b, c, d) = (get(-2), get(-1), get(0), get(1));
            let long = (c.0 - b.0).hypot(c.1 - b.1);
            let n = (long * 1.25).ceil().clamp(1.0, 200.0);
            let heat = (0.42 + 1.3 / (0.6 + long / unit)).min(1.6) * power;
            for s in 0..n as usize {
                let t = s as f32 / n;
                let curve = |a: f32, b: f32, c: f32, d: f32| {
                    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
                };
                let (x, y) = (curve(a.0, b.0, c.0, d.0) - 0.5, curve(a.1, b.1, c.1, d.1) - 0.5);
                if x < 1.0 || y < 1.0 || x >= w as f32 - 2.0 || y >= h as f32 - 2.0 {
                    continue;
                }
                let (ix, iy) = (x as usize, y as usize);
                let (fx, fy) = (x - ix as f32, y - iy as f32);
                for (ox, oy, k) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
                    let at = (iy + oy) * w + ix + ox;
                    let mirror = at + w - 1 - 2 * (ix + ox);
                    for (flare, at) in self.flare.iter_mut().zip([at, mirror]) {
                        flare[at] = flare[at].max(heat * k * 1.3);
                        self.glow[at] = (self.glow[at] + heat * k * dt * 2.6).min(1.3);
                    }
                }
            }
        }
    }
}
