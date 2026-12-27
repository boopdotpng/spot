// Colors out of a cover: its few most telling ones, then those made readable on the terminal's
// background. Worked out in OKLab, where equal steps look equal.

use crate::{canvas::{Rgb, blend, luma}, scenes::Palette};

type Lab = [f32; 3];

fn lab(c: Rgb) -> Lab {
    let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let l = (0.4122215 * r + 0.5363325 * g + 0.0514460 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.107397 * b).cbrt();
    let s = (0.0883025 * r + 0.2817188 * g + 0.6299787 * b).cbrt();
    [0.2104543 * l + 0.7936178 * m - 0.0040721 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.0259040 * l + 0.7827718 * m - 0.8086758 * s]
}

fn from_lab([l, a, b]: Lab) -> Rgb {
    let x = (l + 0.3963378 * a + 0.2158038 * b).powi(3);
    let y = (l - 0.1055613 * a - 0.0638542 * b).powi(3);
    let z = (l - 0.0894842 * a - 1.2914855 * b).powi(3);
    [4.0767417 * x - 3.3077116 * y + 0.2309699 * z, -1.268438 * x + 2.6097574 * y - 0.3413194 * z, -0.0041961 * x - 0.7034186 * y + 1.7076147 * z]
        .map(|v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }.clamp(0.0, 1.0))
}

fn dist(a: Lab, b: Lab) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn chroma(c: Lab) -> f32 {
    c[1].hypot(c[2])
}

/// A cover's five most telling colors, most prominent first: how much of it each fills, and how
/// vivid it is, and unlike the ones already picked.
pub fn extract(px: &[Rgb]) -> [Rgb; 5] {
    const K: usize = 10;
    let px: Vec<Lab> = px.iter().step_by((px.len() / 3000).max(1)).map(|&c| lab(c)).collect();
    if px.is_empty() {
        return [[0.6; 3]; 5];
    }
    // k-means, started from points far apart, so the same cover always gives the same colors
    let mut centers = vec![px[0]];
    while centers.len() < K {
        let far = |p: &Lab| centers.iter().map(|&c| dist(*p, c)).fold(f32::MAX, f32::min);
        centers.push(*px.iter().max_by(|a, b| far(a).total_cmp(&far(b))).expect("not empty"));
    }
    let mut counts = [0f32; K];
    for _ in 0..8 {
        let mut sums = [[0f32; 3]; K];
        counts = [0.0; K];
        for p in &px {
            let k = (0..K).min_by(|&a, &b| dist(*p, centers[a]).total_cmp(&dist(*p, centers[b]))).expect("some centers");
            (0..3).for_each(|i| sums[k][i] += p[i]);
            counts[k] += 1.0;
        }
        for k in (0..K).filter(|&k| counts[k] > 0.0) {
            centers[k] = sums[k].map(|s| s / counts[k]);
        }
    }
    let worth = |k: usize| {
        let share = counts[k] / px.len() as f32;
        // specks are noise, near-black says nothing
        if share < 0.004 { 0.0 } else { share.powf(0.4) * (0.015 + chroma(centers[k])) * (centers[k][0] * 2.5).min(1.0) }
    };
    let mut picked: Vec<usize> = vec![];
    while picked.len() < 5 {
        let score = |k: usize| worth(k) * picked.iter().map(|&p| dist(centers[k], centers[p])).fold(0.35, f32::min);
        picked.push((0..K).max_by(|&a, &b| score(a).total_cmp(&score(b))).expect("some centers"));
    }
    std::array::from_fn(|i| from_lab(centers[picked[i]]))
}

/// The colors brought to where they read on `ground`, each keeping its hue. A cover of one color
/// gets neighbours of it, so there's always a range to draw with.
pub fn palette(raw: &[Rgb; 5], ground: Rgb, light: bool) -> Palette {
    let mut out: Vec<Lab> = vec![];
    for (i, &c) in raw.iter().enumerate() {
        let [l, a, b] = lab(c);
        let l = if light { l.clamp(0.44, 0.58) } else { l.clamp(0.70, 0.86) };
        // vivid ones a little more so; greys stay grey
        let c = chroma([l, a, b]);
        let k = if c > 0.03 { (c * 1.2).clamp(0.07, 0.19) / c } else { 1.0 };
        let mut v = [l, a * k, b * k];
        let mut turn = 0f32;
        while out.iter().any(|&o| dist(o, v) < 0.05) && turn < 2.0 {
            turn += 0.35;
            let (s, co) = (turn * if i % 2 == 0 { 1.0 } else { -1.0 }).sin_cos();
            let dl = if i % 2 == 0 { 0.03 } else { -0.03 };
            v = [(v[0] + dl).clamp(if light { 0.36 } else { 0.62 }, if light { 0.62 } else { 0.92 }), (a * co - b * s) * k, (a * s + b * co) * k];
        }
        out.push(v);
    }
    let lights: [Rgb; 5] = std::array::from_fn(|i| from_lab(out[i]));
    let ink = if light { [0.10, 0.10, 0.12] } else { [0.95, 0.95, 0.96] };
    Palette { ground, lights, ink: blend(ink, lights[0], 0.07), light }
}

/// Part way from one palette to another.
pub fn between(a: &Palette, b: &Palette, t: f32) -> Palette {
    Palette { ground: b.ground, lights: std::array::from_fn(|i| blend(a.lights[i], b.lights[i], t)), ink: blend(a.ink, b.ink, t), light: b.light }
}

#[cfg(test)]
/// Contrast between two colors as WCAG counts it, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let lum = |c: Rgb| {
        let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Black or white, whichever reads on `c`.
pub fn on(c: Rgb) -> Rgb {
    if luma(c) > 0.55 { [0.06, 0.06, 0.07] } else { [0.98; 3] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::rgb;

    #[test]
    fn lab_goes_there_and_back() {
        for c in [0xff8800, 0x123456, 0xffffff, 0x000000, 0x4fb3a9] {
            let (a, b) = (rgb(c), from_lab(lab(rgb(c))));
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{a:?} {b:?}");
        }
    }

    #[test]
    fn the_vivid_part_of_a_dull_cover_leads() {
        // mostly grey, a fifth of it orange
        let px: Vec<Rgb> = (0..1000).map(|i| if i % 5 == 0 { rgb(0xf07020) } else { rgb(0x606468) }).collect();
        let [first, ..] = extract(&px);
        assert!(first[0] > first[2] + 0.4, "{first:?}");
    }

    #[test]
    fn every_light_reads_on_dark_and_light() {
        let covers: [&[u32]; 4] = [&[0x000000], &[0xffffff, 0xf8f8f0], &[0x200040, 0xff0000, 0x00ff00], &[0x808080]];
        for cover in covers {
            let px: Vec<Rgb> = cover.iter().cycle().take(500).map(|&c| rgb(c)).collect();
            for (ground, light) in [(rgb(0x1a1918), false), (rgb(0xffffff), true)] {
                let p = palette(&extract(&px), ground, light);
                for l in p.lights {
                    assert!(contrast(l, ground) > 3.0, "{cover:x?} {l:?} on {ground:?}: {}", contrast(l, ground));
                }
                assert!(contrast(p.ink, ground) > 10.0);
            }
        }
    }
}
