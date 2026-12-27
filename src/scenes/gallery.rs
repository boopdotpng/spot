// The scenes played to made-up music, for tests, and for looking at:
//
//   SCENES_OUT=/tmp/scenes cargo test --release gallery -- --ignored --nocapture
//
// writes each one's frames as the terminal would show them (two colors to a cell), 3x, and says
// what a frame costs. SCENES_SIZE=280x160, SCENES_LIGHT=1, SCENES_ONLY=vinyl and
// SCENES_COVER=<image file, or part of its name in the cache> change what's drawn.

use super::*;
use crate::{canvas::{Blocks, luma, rgb}};
use image::{Rgb as Px, RgbImage};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use std::{collections::HashMap, path::Path, time::Instant};

/// A band at 118 bpm: kick, off-beat bass, hats, a tune with harmonics. Quiet for its last bar.
fn play(t: f32, sound: &mut Sound, dt: f32) {
    let beat = t * 118.0 / 60.0;
    let soft = if beat % 16.0 > 14.0 { 0.25 } else { 1.0 };
    let kick = (-(beat.fract()) * 5.0).exp() * soft;
    let bass = (-((beat + 0.5).fract()) * 2.5).exp() * 0.7 * soft;
    let hat = (-((beat * 2.0).fract()) * 6.0).exp() * 0.6 * soft;
    let snare = if beat as u32 % 2 == 1 { (-(beat.fract()) * 7.0).exp() * soft } else { 0.0 };
    let note = [0.0, 3.0, 7.0, 10.0, 7.0, 5.0, 3.0, 12.0][(beat * 2.0) as usize % 8];
    let tune = 0.45 + 0.4 * (-((beat * 2.0).fract()) * 2.0).exp();
    let bump = |b: f32, at: f32, wide: f32| (-((b - at) / wide).powi(2)).exp();
    for (i, out) in sound.bands.iter_mut().enumerate() {
        let b = i as f32;
        let mut v = kick * bump(b, 3.0, 3.0) + bass * bump(b, 7.0 + note * 0.15, 1.8) + hat * bump(b, 43.0, 5.0) + snare * bump(b, 30.0, 11.0) * 0.6;
        for k in 1..5 {
            v += tune / k as f32 * bump(b, 17.0 + note * 0.67 + 8.0 * (k as f32).log2(), 1.2);
        }
        v = (v * (0.8 + 0.4 * hash((t * 40.0) as u32 * 64 + i as u32))).min(1.0);
        *out += (v - *out) * ease(if v > *out { 40.0 } else { 7.0 }, dt);
    }
    let mean = |r: std::ops::Range<usize>| sound.bands[r.clone()].iter().sum::<f32>() / r.len() as f32;
    (sound.bass, sound.mid, sound.treble, sound.level) = (mean(0..11), mean(11..30), mean(30..BANDS), mean(0..BANDS));
    let beats = beat as u64 + 1;
    sound.beat = if beats != sound.beats { 1.0 } else { sound.beat * (-dt * 8.0).exp() };
    sound.beats = beats;
    for (i, w) in sound.wave.iter_mut().enumerate() {
        let s = i as f32 / 44100.0;
        let f = 220.0 * 2f32.powf(note / 12.0);
        let tone = |f: f32, ph: f32| (TAU * f * (s + t) + ph).sin();
        let mid = 0.55 * kick * tone(58.0, 0.0) + 0.4 * bass * tone(110.0, 0.0) + 0.3 * tune * tone(f, 0.0) + 0.15 * tune * tone(f * 2.0, 1.0);
        let side = 0.16 * tune * tone(f * 1.5, t * 2.0) + 0.12 * hat * (hash((t * 1000.0) as u32 * 512 + i as u32) - 0.5) + 0.1 * tone(f * 3.01, 0.3);
        *w = ((mid + side).clamp(-1.0, 1.0) * soft, (mid - side).clamp(-1.0, 1.0) * soft);
    }
}

fn hush(sound: &mut Sound, dt: f32) {
    sound.bands.iter_mut().for_each(|b| *b *= (-dt * 7.0).exp());
    for v in [&mut sound.bass, &mut sound.mid, &mut sound.treble, &mut sound.level, &mut sound.beat] {
        *v *= (-dt * 7.0).exp();
    }
    sound.wave.fill((0.0, 0.0));
}

/// Five colors from a cover, prominent and apart from each other, made readable on the ground.
fn palette(cover: Option<&Cover>, light: bool) -> Palette {
    let mut bins: HashMap<[u8; 3], (f32, Rgb)> = HashMap::new();
    for p in cover.map_or(&[][..], |c| &c.px) {
        let vivid = p.iter().copied().fold(0.0, f32::max) - p.iter().copied().fold(1.0, f32::min);
        let b = bins.entry(p.map(|v| (v * 5.99) as u8)).or_default();
        let k = 0.01 + vivid * vivid;
        *b = (b.0 + k, std::array::from_fn(|i| b.1[i] + p[i] * k));
    }
    let mut all: Vec<(f32, Rgb)> = bins.values().map(|&(n, s)| (n, scale(s, 1.0 / n))).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut lights: Vec<Rgb> = vec![];
    for apart in [0.35, 0.2, 0.1] {
        for &(_, col) in &all {
            if lights.len() < 5 && lights.iter().all(|l| (0..3).map(|i| (l[i] - col[i]).abs()).sum::<f32>() > apart) {
                lights.push(col);
            }
        }
    }
    let spare = [0xd0924a, 0x4fb3a9, 0xa98be0, 0xe58fb6, 0x9cbf6b].map(rgb);
    lights.extend_from_slice(&spare[lights.len().min(5)..]);
    let readable = |c: Rgb| match luma(c) {
        l if !light && l < 0.45 => blend(scale(c, (0.4 / l.max(0.05)).min(2.5)), [1.0; 3], 0.12),
        l if light && l > 0.5 => scale(c, 0.5 / l),
        _ => c,
    };
    let (ground, ink) = if light { (rgb(0xfaf6ee), rgb(0x3a3029)) } else { (rgb(0x14131a), rgb(0xd6c8b4)) };
    Palette { ground, ink, light, lights: std::array::from_fn(|i| readable(lights[i])) }
}

/// Which pixels each character fills. The canvas keeps its table to itself, so ask it, by
/// drawing: the glyph is always the smaller part of a cell.
fn glyphs() -> HashMap<String, u8> {
    let area = Rect::new(0, 0, 1, 1);
    (0..=255u8).filter(|b| b.count_ones() <= 4).map(|bits| {
        let mut c = Canvas::new(1, 1, [0.0; 3]);
        (0..8).filter(|i| bits >> i & 1 == 1).for_each(|i| c.set(i % 2, i / 2, [1.0; 3]));
        let mut buf = Buffer::empty(area);
        c.render(&mut buf, area, Blocks::Octants);
        // half and half, either side may be the glyph: its color says which
        let bits = if bits != 0 && buf[(0, 0)].fg != Color::Rgb(255, 255, 255) { !bits } else { bits };
        (buf[(0, 0)].symbol().to_string(), bits)
    }).collect()
}

fn photograph(buf: &Buffer, glyphs: &HashMap<String, u8>, ground: Rgb) -> RgbImage {
    let area = buf.area;
    let px = |c: Color| match c {
        Color::Rgb(r, g, b) => Px([r, g, b]),
        _ => Px(ground.map(|v| (v * 255.0) as u8)),
    };
    RgbImage::from_fn(area.width as u32 * 6, area.height as u32 * 12, |x, y| {
        let (x, y) = (x / 3, y / 3);
        let cell = &buf[((x / 2) as u16, (y / 4) as u16)];
        let on = glyphs[cell.symbol()] >> (y % 4 * 2 + x % 2) & 1 == 1;
        px(if on { cell.fg } else { cell.bg })
    })
}

fn load(path: &Path) -> Option<Cover> {
    let img = image::load_from_memory(&std::fs::read(path).ok()?).ok()?.to_rgb8();
    let side = img.width().min(img.height()) as usize;
    let px = (0..side * side).map(|i| img.get_pixel((i % side) as u32, (i / side) as u32).0.map(|v| v as f32 / 255.0));
    Some(Cover { side, px: px.collect() })
}

fn find_cover() -> Option<Cover> {
    let want = std::env::var("SCENES_COVER").unwrap_or("ab67616d00001e02".into());
    if want == "none" {
        return None;
    }
    let dir = Path::new(&std::env::var("HOME").ok()?).join(".cache/spot/art");
    let mut names: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(&want)).collect();
    names.sort();
    load(Path::new(&want)).or_else(|| load(names.first()?))
}

#[test]
#[ignore = "writes pictures, for looking at"]
fn gallery() {
    let out = std::env::var("SCENES_OUT").expect("SCENES_OUT: where to put the pictures");
    std::fs::create_dir_all(&out).unwrap();
    let var = |k: &str, or: &str| std::env::var(k).unwrap_or(or.into());
    let size = var("SCENES_SIZE", "280x160");
    let (w, h) = size.split_once('x').map(|(w, h)| (w.parse::<u16>().unwrap() / 2, h.parse::<u16>().unwrap() / 4)).unwrap();
    let (cover, light) = (find_cover(), var("SCENES_LIGHT", "0") == "1");
    let palette = palette(cover.as_ref(), light);
    let (only, glyphs, area) = (var("SCENES_ONLY", ""), glyphs(), Rect::new(0, 0, w, h));
    for mut scene in all() {
        if !only.is_empty() && !only.split(',').any(|o| o == scene.name()) {
            continue;
        }
        let (dt, mut t, mut spent, mut worst, mut changed) = (1.0 / 30.0, 0.0f32, 0.0, 0.0f64, 0);
        let mut sound = Sound::default();
        let mut c = Canvas::new(w, h, palette.ground);
        let mut last = Buffer::empty(area);
        // playing for 12 seconds, then paused for 4
        let frames = 480;
        for f in 0..frames {
            let playing = t < 12.0;
            if playing { play(t, &mut sound, dt) } else { hush(&mut sound, dt) }
            let m = Moment { sound: &sound, palette: &palette, cover: cover.as_ref(), t, dt, progress: 0.2 + t / 40.0, playing };
            let at = Instant::now();
            scene.draw(&mut c, &m);
            let took = at.elapsed().as_secs_f64() * 1000.0;
            (spent, worst) = (spent + took, worst.max(took));
            let mut buf = Buffer::empty(area);
            c.render(&mut buf, area, Blocks::Octants);
            changed += if playing { last.diff(&buf).len() } else { 0 };
            if [100, 191, 246, 251, 350, 479].contains(&f) {
                photograph(&buf, &glyphs, palette.ground).save(format!("{out}/{}-{f}.png", scene.name())).unwrap();
            }
            last = buf;
            t += dt;
        }
        println!("{:8} {:5.2} ms a frame, {worst:5.2} at worst, {:3.0}% of cells change", scene.name(), spent / frames as f64,
            changed as f64 / 360.0 / (w as f64 * h as f64) * 100.0);
    }
}

#[test]
fn every_scene_draws_at_any_size() {
    let mut sound = Sound::default();
    let cover = Cover { side: 7, px: (0..49).map(|i| [hash(i), hash(i + 50), hash(i + 100)]).collect() };
    let dot = Cover { side: 1, px: vec![[0.5; 3]] };
    for mut scene in all() {
        for (light, cover) in [(false, None), (true, Some(&cover)), (false, Some(&dot))] {
            let palette = palette(cover, light);
            for (cols, rows) in [(1, 1), (400, 1), (1, 120), (3, 2), (300, 90), (60, 15)] {
                let mut c = Canvas::new(cols, rows, palette.ground);
                // a stopped clock, a stall, and backwards progress among them
                for (i, dt) in [0.0, 0.016, 0.1, 5.0, 0.03, 0.03, 0.03, 0.1, 0.1, 0.1].into_iter().enumerate() {
                    let playing = i != 6;
                    if i % 4 == 3 { sound = Sound::default() } else { play(i as f32 * 0.5, &mut sound, dt) }
                    let m = Moment { sound: &sound, palette: &palette, cover, t: i as f32 * 0.5, dt, progress: 1.1 - i as f32 * 0.13, playing };
                    scene.draw(&mut c, &m);
                }
                let odd = (0..c.w * c.h).find(|i| c.get(i % c.w, i / c.w).iter().any(|v| !v.is_finite()));
                assert_eq!(odd, None, "{} at {cols}x{rows}", scene.name());
            }
        }
    }
}

#[test]
fn a_beat_isnt_a_flash() {
    let palette = palette(None, false);
    for mut scene in all() {
        let (mut sound, mut c, mut t) = (Sound::default(), Canvas::new(70, 20, palette.ground), 0.0);
        let mut seen: Vec<f32> = vec![];
        for _ in 0..240 {
            play(t, &mut sound, 1.0 / 30.0);
            scene.draw(&mut c, &Moment { sound: &sound, palette: &palette, cover: None, t, dt: 1.0 / 30.0, progress: 0.5, playing: true });
            seen.push((0..c.w * c.h).map(|i| luma(c.get(i % c.w, i / c.w))).sum::<f32>() / (c.w * c.h) as f32);
            t += 1.0 / 30.0;
        }
        // 3 frames is a tenth of a second
        let jump = seen[30..].windows(4).map(|w| (w[3] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.08, "{} jumps by {jump}", scene.name());
    }
}
