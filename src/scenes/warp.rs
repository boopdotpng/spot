// Flying down a tunnel of stars toward the cover, the light at the end of it. The stars are the
// cover too: each has the color of the place it left. The bass is the throttle, and every beat
// lets go a frame, the shape of the sleeve, that rushes past.

use super::*;

const FAR: f32 = 1.0;
const NEAR: f32 = 0.035;

struct Star {
    x: f32, // across the tunnel, -1..1
    y: f32,
    z: f32, // how far off: FAR down to NEAR
    seed: u32,
}

#[derive(Default)]
pub struct Warp {
    stars: Vec<Star>,
    frames: Vec<(f32, f32, usize)>, // how far off, its tilt, which light
    speed: f32,
    surge: f32,
    roll: f32,
    size: f32,
    beats: Beats,
    print: Print,
}

fn star(seed: u32, z: f32) -> Star {
    // off the axis, or it would sit on the cover all the way in
    let (a, r) = (hash(seed) * TAU, 0.10 + 1.0 * hash(seed ^ 0xabc_def).powf(0.75));
    Star { x: a.cos() * r, y: a.sin() * r, z, seed }
}

impl Scene for Warp {
    fn name(&self) -> &'static str {
        "warp"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        let (w, h) = (c.w as f32, c.h as f32);
        let want = ((w * h / 110.0) as usize).clamp(30, 1100);
        while self.stars.len() < want {
            let i = self.stars.len() as u32;
            self.stars.push(star(i, NEAR + (FAR - NEAR) * hash(i ^ 0x5555)));
        }
        self.stars.truncate(want);

        if self.beats.landed(m) {
            self.surge = 1.0;
            if self.frames.last().is_none_or(|f| f.0 < 0.88) {
                self.frames.push((FAR, self.roll, self.beats.0 as usize % 3));
            }
        }
        self.surge *= (-dt * 3.2).exp();
        let throttle = if m.playing { 0.13 + 0.45 * m.sound.bass * m.sound.bass } else { 0.018 };
        self.speed += (throttle - self.speed) * ease(3.0, dt);
        let speed = self.speed + 0.42 * self.surge * (self.speed * 6.0).min(1.0);
        self.roll += dt * (0.03 + 0.12 * speed);
        self.size += (m.sound.bass - self.size) * ease(9.0, dt);

        c.clear();
        // the way ahead wanders
        let (cx, cy) = (w * (0.5 + 0.045 * (m.t * 0.23).sin()), h * (0.45 + 0.05 * (m.t * 0.31).cos()));
        let reach = h * 0.24;
        let (sin, cos) = self.roll.sin_cos();
        let print = self.print.get(m, 48);

        // the frames, far ones first
        self.frames.retain_mut(|f| {
            f.0 -= dt * (speed * 0.8 + 0.12);
            f.0 > 0.06
        });
        for &(z, tilt, light) in &self.frames {
            let r = reach * 0.62 / z;
            let (s, k) = (self.roll + (self.roll - tilt) * 2.0).sin_cos();
            let corner = |i: usize| {
                let (x, y) = [(-r, -r), (r, -r), (r, r), (-r, r)][i % 4];
                (cx + x * k - y * s, cy + x * s + y * k)
            };
            let a = smooth(FAR, 0.72, z) * smooth(0.06, 0.22, z) * 0.55;
            let deep = 1.0 + 0.035 / z;
            for i in 0..4 {
                let (from, to) = (corner(i), corner(i + 1));
                c.line(from, to, p.lights[light], a);
                // a second edge just behind, for thickness, once it's close enough to see
                let behind = |(x, y): (f32, f32)| (cx + (x - cx) / deep, cy + (y - cy) / deep);
                if z < 0.6 {
                    c.line(behind(from), behind(to), p.lights[light], a * 0.45);
                    c.line(from, behind(from), p.lights[light], a * 0.45);
                }
            }
        }

        // how long a star smears: what it covers in a shutter's time
        let shutter = 0.004 + speed * 0.34;
        for s in &mut self.stars {
            s.z -= speed * dt * (0.75 + 0.5 * hash(s.seed ^ 0x77));
            if s.z < NEAR {
                *s = star(s.seed.wrapping_mul(31).wrapping_add(17), FAR);
            }
            let (x, y) = (s.x * cos - s.y * sin, s.x * sin + s.y * cos);
            let at = |z: f32| (cx + x * reach * 1.5 / z, cy + y * reach * 1.5 / z);
            let (head, tail) = (at(s.z), at(s.z + shutter * (0.15 + s.z)));
            if tail.0 < -2.0 || tail.0 > w + 2.0 || tail.1 < -2.0 || tail.1 > h + 2.0 {
                s.z = 0.0; // gone past: come round again next time
                continue;
            }
            let near = 1.0 - s.z;
            let from = print.at(0.5 + s.x * 0.5, 0.5 + s.y * 0.5);
            // the cover's color, kept bright enough to be a star
            let light = p.lights[s.seed as usize % 5];
            let far_from_ground = (crate::canvas::luma(from) - crate::canvas::luma(p.ground)).abs();
            let col = blend(light, from, smooth(0.2, 0.5, far_from_ground) * 0.8);
            let a = smooth(FAR, 0.8, s.z) * (0.30 + 0.9 * near);
            // brightest at its head
            let mid = ((head.0 + tail.0) / 2.0, (head.1 + tail.1) / 2.0);
            c.line(tail, mid, col, a * 0.45);
            c.line(mid, head, col, a);
            if near > 0.62 {
                c.dot(head.0, head.1, (near - 0.62) * h * 0.016, p.lit(col, 1.0 + 0.3 * near), a);
            }
        }

        // the end of the tunnel
        let half = h * (0.075 + 0.022 * self.size + 0.012 * self.surge);
        let (s, k) = (self.roll * 0.5).sin_cos();
        let r = (half * 2.6) as i32;
        for y in -r..=r {
            for x in -r..=r {
                let (fx, fy) = (x as f32, y as f32);
                let (u, v) = (fx * k + fy * s, fy * k - fx * s);
                let out = u.abs().max(v.abs()) - half;
                let (px, py) = ((cx + fx) as i32, (cy + fy) as i32);
                let pic = || print.at(0.5 + u / half * 0.5, 0.5 + v / half * 0.5);
                if out < 0.5 {
                    // an edge, or a dark cover is only a hole
                    let edge = smooth(-1.6, -0.4, out) * 0.55;
                    c.over(px, py, blend(pic(), p.lights[0], edge), 0.5 - out);
                } else {
                    let off = (u.abs() - half).max(0.0).hypot((v.abs() - half).max(0.0)) / half;
                    let a = 0.4 * (1.0 - off / 1.5).max(0.0).powi(2);
                    if a > 0.01 {
                        c.over(px, py, pic(), a);
                    }
                }
            }
        }
    }
}
