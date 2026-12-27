// The cover in tiles. A beat strikes it somewhere, and the blow travels out from there, throwing
// tiles off as it passes; they tumble, show their backs, and find their way home. Between beats
// each column of it stands a little taller with its band. Its edges light the dark around it.

use super::*;

#[derive(Default, Clone)]
struct Tile {
    x: f32, // away from its place, in the picture's sides
    y: f32,
    vx: f32,
    vy: f32,
    spin: f32, // turned in its plane
    vspin: f32,
    flip: f32, // turned over
    vflip: f32,
}

struct Blow {
    x: f32,
    y: f32,
    age: f32,
    force: f32,
    reach: f32, // how far across the picture it's felt
}

#[derive(Default)]
pub struct Mosaic {
    n: usize, // tiles to a side
    tiles: Vec<Tile>,
    blows: Vec<Blow>,
    calm: Calm,
    beats: Beats,
    since: f32, // seconds since a big one
    quiet: f32, // and since any
    print: Print,
}

/// How fast a blow travels, in sides a second.
const FRONT: f32 = 2.6;

impl Scene for Mosaic {
    fn name(&self) -> &'static str {
        "mosaic"
    }

    fn draw(&mut self, c: &mut Canvas, m: &Moment) {
        let (dt, p) = (step(m), m.palette);
        let (w, h) = (c.w as f32, c.h as f32);
        // whole pixels to a tile, so that at rest there are no seams
        let want = (h * 0.86).min(w * 0.8);
        let n = ((want / 7.0) as usize).clamp(4, 24);
        let size = (want / n as f32).floor().max(1.0);
        let side = size * n as f32;
        if self.n != n {
            self.n = n;
            self.tiles = vec![Tile::default(); n * n];
        }
        self.calm.follow(m, 9.0);
        self.since += dt;
        self.quiet += dt;
        if self.beats.landed(m) && self.quiet > 0.4 {
            self.quiet = 0.0;
            let k = self.beats.0 as u32;
            // now and then the whole thing goes; the rest are taps
            let big = self.since > 3.0;
            if big {
                self.since = 0.0;
            }
            let force = (0.55 + 0.6 * m.sound.bass) * if big { 1.5 } else { 0.55 };
            self.blows.push(Blow { x: 0.15 + 0.7 * hash(k * 2), y: 0.15 + 0.7 * hash(k * 2 + 1), age: 0.0, force, reach: if big { 1.4 } else { 0.42 } });
        }
        self.tumble(dt, m);

        c.clear();
        let (left, top) = (((w - side) * 0.62).floor(), ((h - side) * 0.42).floor());
        let print = self.print.get(m, side as usize);
        // the light it throws: each place takes the edge nearest it
        let fall = side * 0.32;
        for y in 0..c.h {
            for x in (left - fall).max(0.0) as usize..((left + side + fall) as usize).min(c.w) {
                let (u, v) = (x as f32 + 0.5 - left, y as f32 + 0.5 - top);
                let (nu, nv) = (u.clamp(0.0, side), v.clamp(0.0, side));
                let off = (u - nu).hypot(v - nv) / fall;
                if off > 0.0 && off < 1.0 {
                    let col = print.at(0.03 + 0.94 * nu / side, 0.03 + 0.94 * nv / side);
                    c.over(x as i32, y as i32, col, 0.30 * (1.0 - off).powi(3));
                }
            }
        }
        // those at rest first, so the loose ones fly over them
        let mut order: Vec<(f32, usize)> = self.tiles.iter().enumerate().map(|(i, t)| (t.x.hypot(t.y) + t.flip.abs() * 0.02, i)).collect();
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (off, i) in order {
            let t = &self.tiles[i];
            let (u, v) = ((i % n) as f32, (i / n) as f32);
            let (cx, cy) = (left + (u + 0.5) * size + t.x * side, top + (v + 0.5) * size + t.y * side);
            let near = 1.0 + (off * 1.2).min(0.7); // thrown toward us
            let turn = t.flip.cos();
            let (half_x, half_y) = (size * 0.5 * near * turn.abs().max(0.08), size * 0.5 * near);
            let (s, k) = t.spin.sin_cos();
            let r = half_x.hypot(half_y) + 1.0;
            let back = p.lights[i * 7 % 5];
            let sheen = (t.flip.sin() * 0.5).max(0.0);
            for py in (cy - r).floor() as i32..=(cy + r) as i32 {
                for px in (cx - r).floor() as i32..=(cx + r) as i32 {
                    let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
                    let (a, b) = (dx * k + dy * s, dy * k - dx * s);
                    let cover = (half_x - a.abs() + 0.5).min(1.0) * (half_y - b.abs() + 0.5).min(1.0);
                    if half_x - a.abs() <= -0.5 || half_y - b.abs() <= -0.5 {
                        continue;
                    }
                    let col = if turn > 0.0 {
                        let (fu, fv) = ((a / half_x * 0.5 + 0.5).clamp(0.0, 1.0), (b / half_y * 0.5 + 0.5).clamp(0.0, 1.0));
                        // pixel for pixel at rest
                        let q = |at: f32, f: f32| ((at + f) * size - 0.5) / (side - 1.0);
                        blend(print.at(q(u, fu), q(v, fv)), [1.0; 3], sheen * 0.6)
                    } else {
                        scale(back, 0.65 + 0.35 * turn.abs())
                    };
                    c.over(px, py, col, cover);
                }
            }
        }
    }
}

impl Mosaic {
    fn tumble(&mut self, dt: f32, m: &Moment) {
        let n = self.n as f32;
        let calm = &self.calm.0;
        // in short steps, so the springs hold at 10 frames a second
        let steps = (dt / 0.02).ceil().max(1.0);
        let dt = dt / steps;
        for _ in 0..steps as usize {
            for (i, t) in self.tiles.iter_mut().enumerate() {
                let (u, v) = (((i % self.n) as f32 + 0.5) / n, ((i / self.n) as f32 + 0.5) / n);
                for b in &self.blows {
                    let (dx, dy) = (u - b.x, v - b.y);
                    let d = dx.hypot(dy).max(0.02);
                    if !(b.age..b.age + dt).contains(&(d / FRONT)) {
                        continue;
                    }
                    let own = |k: u32| hash((i as u32 * 13 + k).wrapping_add((b.x * 1e6) as u32)) - 0.5;
                    // some hold on: it's a break, not a zoom
                    let hit = b.force * (1.0 - d / b.reach).max(0.0) * (0.25 + 1.6 * hash(i as u32 * 3 + (b.y * 1e6) as u32).powi(2));
                    t.vx += (dx / d + own(0)) * hit * 1.9;
                    t.vy += (dy / d + own(1)) * hit * 1.5;
                    t.vspin += own(2) * hit * 22.0;
                    t.vflip += (0.5 + own(3)) * hit * 26.0;
                }
                // slow to leave where it's thrown, then home quicker
                let (k, drag) = (15.0, 4.6);
                let lift = band(calm, u * 0.9).powi(2) * 0.035 * (1.0 - v);
                t.vx += (-t.x * k - t.vx * drag) * dt;
                t.vy += ((-lift - t.y) * k - t.vy * drag) * dt;
                t.vspin += (-t.spin * k - t.vspin * drag) * dt;
                t.vflip += (-t.flip * k - t.vflip * drag) * dt;
                t.x += t.vx * dt;
                t.y += t.vy * dt;
                t.spin += t.vspin * dt;
                t.flip += t.vflip * dt;
            }
            self.blows.retain_mut(|b| {
                b.age += dt;
                b.age < 1.6 / FRONT
            });
        }
        if !m.playing {
            // come to rest exactly, so a paused picture is still
            for t in &mut self.tiles {
                if t.x.abs() + t.y.abs() < 0.002 && t.vx.abs() + t.vy.abs() < 0.01 && t.flip.abs() + t.spin.abs() < 0.02 {
                    *t = Tile::default();
                }
            }
        }
    }
}
