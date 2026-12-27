// Pixels in a terminal: a canvas with 2 pixels across and 4 down to a cell (about square), drawn
// as octants, the 2x4 block characters, each cell in the two colors that suit it best. Where the
// terminal's font may lack octants, half blocks: 1 across and 2 down.

use ratatui::{buffer::Buffer, layout::Rect, style::Color};

/// A color, each channel 0..1.
pub type Rgb = [f32; 3];

pub fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|sh| ((hex >> sh) & 0xff) as f32 / 255.0)
}

/// `a` moved `t` of the way toward `b`.
pub fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn scale(a: Rgb, k: f32) -> Rgb {
    a.map(|c| c * k)
}

pub fn luma(c: Rgb) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// Which characters the terminal can be trusted to draw.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Blocks {
    Octants,
    #[default]
    Halves,
}

/// Lettering's or an icon's coverage, 0..1 a pixel, to ink onto a canvas.
#[derive(Clone, Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub ink: Vec<f32>,
}

pub struct Canvas {
    pub w: usize, // pixels: 2 to a cell
    pub h: usize, // 4 to a cell
    /// The terminal's own background: cells left this color are left alone (so a see-through
    /// terminal stays see-through).
    pub ground: Rgb,
    /// Something shows through the cells left alone (glow.rs), so what's drawn has hard edges: a
    /// pixel part way to the ground would be a dark speck over it.
    pub hard: bool,
    px: Vec<Rgb>,
}

impl Canvas {
    pub fn new(cols: u16, rows: u16, ground: Rgb) -> Canvas {
        let (w, h) = (cols as usize * 2, rows as usize * 4);
        Canvas { w, h, ground, hard: false, px: vec![ground; w * h] }
    }

    pub fn clear(&mut self) {
        self.px.fill(self.ground);
    }

    pub fn get(&self, x: usize, y: usize) -> Rgb {
        self.px[y * self.w + x]
    }

    /// Off the canvas is fine, here and below: nothing's drawn there.
    pub fn set(&mut self, x: i32, y: i32, c: Rgb) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }

    /// Paint `c` over a pixel, `a` of the way to opaque.
    pub fn over(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let p = &mut self.px[y as usize * self.w + x as usize];
            *p = blend(*p, c, a.clamp(0.0, 1.0));
        }
    }

    /// Every pixel from a function of its place.
    pub fn fill(&mut self, mut f: impl FnMut(usize, usize) -> Rgb) {
        for (i, p) in self.px.iter_mut().enumerate() {
            *p = f(i % self.w, i / self.w);
        }
    }

    /// What's on `other`, one this size.
    pub fn copy(&mut self, other: &Canvas) {
        self.px.copy_from_slice(&other.px);
    }

    /// Rows `from`..`to` faded toward `c`, from not at all at the top to `a` (reached a third of
    /// the way down).
    pub fn shade(&mut self, from: usize, to: usize, c: Rgb, a: f32) {
        for y in from..to.min(self.h) {
            let k = ((y - from) as f32 * 3.0 / (to - from) as f32).min(1.0);
            for x in 0..self.w {
                self.over(x as i32, y as i32, c, a * k * k * (3.0 - 2.0 * k));
            }
        }
    }

    /// A smooth dot of radius `r`, centered at `x`, `y`.
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        for py in (y - r - 1.0).floor() as i32..=(y + r + 1.0).ceil() as i32 {
            for px in (x - r - 1.0).floor() as i32..=(x + r + 1.0).ceil() as i32 {
                let d = ((px as f32 - x).powi(2) + (py as f32 - y).powi(2)).sqrt();
                let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.over(px, py, c, a * cover);
                }
            }
        }
    }

    /// A smooth one pixel line.
    pub fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), c: Rgb, a: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 4096.0);
        for i in 0..=steps as i32 {
            let t = i as f32 / steps;
            let (x, y) = (x0 + dx * t, y0 + dy * t);
            // shared between the two pixels it falls between, across the way it runs
            if dx.abs() >= dy.abs() {
                let f = y - y.floor();
                self.over(x.round() as i32, y.floor() as i32, c, a * (1.0 - f));
                self.over(x.round() as i32, y.floor() as i32 + 1, c, a * f);
            } else {
                let f = x - x.floor();
                self.over(x.floor() as i32, y.round() as i32, c, a * (1.0 - f));
                self.over(x.floor() as i32 + 1, y.round() as i32, c, a * f);
            }
        }
    }

    /// `m` with its top left at `x`, `y`, colored by the place inside it.
    pub fn ink(&mut self, m: &Mask, x: i32, y: i32, a: f32, color: impl Fn(usize, usize) -> Rgb) {
        for my in 0..m.h {
            for mx in 0..m.w {
                // nearly all or nothing: a cell has two colors, and a grey edge would be a third
                let k = ((m.ink[my * m.w + mx] - 0.38) / 0.24).clamp(0.0, 1.0);
                let k = if self.hard { k.round() } else { k };
                if k > 0.0 {
                    self.over(x + mx as i32, y + my as i32, color(mx, my), a * k);
                }
            }
        }
    }

    /// Put it on screen with its top left at `area`'s, as much as fits.
    pub fn render(&self, buf: &mut Buffer, area: Rect, blocks: Blocks) {
        let area = area.intersection(buf.area);
        for cy in 0..(area.height as usize).min(self.h / 4) {
            for cx in 0..(area.width as usize).min(self.w / 2) {
                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                let px: [Rgb; 8] = std::array::from_fn(|i| self.px[(cy * 4 + i / 2) * self.w + cx * 2 + i % 2]);
                let (glyph, fg, bg) = match blocks {
                    Blocks::Octants => octant(&px, self.ground),
                    Blocks::Halves => halves(&px),
                };
                let (fg, bg) = (shade(fg), shade(bg));
                let ground = shade(self.ground);
                cell.reset();
                if fg == bg {
                    if bg != ground {
                        cell.set_bg(bg);
                    }
                    continue;
                }
                cell.set_symbol(glyph).set_fg(fg);
                if bg != ground {
                    cell.set_bg(bg);
                }
            }
        }
    }
}

fn shade(c: Rgb) -> Color {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color::Rgb(r, g, b)
}

fn mean(px: impl Iterator<Item = Rgb>) -> Rgb {
    let (sum, n) = px.fold(([0.0; 3], 0.0), |(s, n), p| ([s[0] + p[0], s[1] + p[1], s[2] + p[2]], n + 1.0));
    scale(sum, 1.0 / f32::max(n, 1.0))
}

fn halves(px: &[Rgb; 8]) -> (&'static str, Rgb, Rgb) {
    ("▀", mean(px[..4].iter().copied()), mean(px[4..].iter().copied()))
}

/// The octant and its two colors: the pixels split where the channel that varies most is halfway,
/// each side its average. The background is the ground if that's one side (then it isn't painted,
/// and what's behind the cell shows), else the larger side, so thin lines are glyphs on it.
fn octant(px: &[Rgb; 8], ground: Rgb) -> (&'static str, Rgb, Rgb) {
    let span = |ch: usize| px.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[ch]), hi.max(p[ch])));
    let (ch, (lo, hi)) = (0..3).map(|c| (c, span(c))).max_by(|a, b| (a.1.1 - a.1.0).total_cmp(&(b.1.1 - b.1.0))).expect("three channels");
    if hi - lo < 0.02 {
        let c = mean(px.iter().copied());
        return (" ", c, c);
    }
    let half = (lo + hi) / 2.0;
    let mut bits = (0..8).filter(|&i| px[i][ch] > half).fold(0u8, |b, i| b | 1 << i);
    if bits.count_ones() > 4 {
        bits = !bits;
    }
    let side = |bits: u8, on: bool| mean((0..8).filter(|&i| (bits >> i & 1 == 1) == on).map(|i| px[i]));
    if shade(side(bits, true)) == shade(ground) {
        bits = !bits;
    }
    (OCTANTS[bits as usize], side(bits, true), side(bits, false))
}

/// The character with the octants in `bits` filled: bit 0 the top left, 1 the top right, and so
/// on down. The ones that were already block characters keep their old places; the rest run
/// from U+1CD00 in order.
static OCTANTS: std::sync::LazyLock<[&'static str; 256]> = std::sync::LazyLock::new(|| {
    const OLD: [(u8, char); 26] = [
        (0, ' '), (255, '█'), (5, '▘'), (10, '▝'), (80, '▖'), (160, '▗'), (15, '▀'), (240, '▄'), (85, '▌'), (170, '▐'),
        (165, '▚'), (90, '▞'), (95, '▛'), (175, '▜'), (245, '▙'), (250, '▟'), (192, '▂'), (252, '▆'),
        (3, '\u{1FB82}'), (63, '\u{1FB85}'), (1, '\u{1CEA8}'), (2, '\u{1CEAB}'), (64, '\u{1CEA3}'), (128, '\u{1CEA0}'),
        (20, '\u{1FBE6}'), (40, '\u{1FBE7}'),
    ];
    let mut next = 0x1CD00;
    std::array::from_fn(|bits| {
        let c = OLD.iter().find(|&&(b, _)| b as usize == bits).map_or_else(|| {
            next += 1;
            char::from_u32(next - 1).expect("in the octants' block")
        }, |&(_, c)| c);
        &*c.to_string().leak()
    })
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octants_run_from_3_to_2345678() {
        assert_eq!(OCTANTS[4], "\u{1CD00}"); // BLOCK OCTANT-3
        assert_eq!(OCTANTS[254], "\u{1CDE5}"); // BLOCK OCTANT-2345678
        assert_eq!(OCTANTS[15], "▀");
        // each takes one cell, as ratatui counts them
        assert!(OCTANTS.iter().all(|o| unicode_width::UnicodeWidthStr::width(*o) == 1));
    }

    #[test]
    fn untouched_cells_are_left_to_the_terminal() {
        let mut c = Canvas::new(2, 1, rgb(0x101010));
        c.set(2, 0, [1.0; 3]);
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
        c.render(&mut buf, Rect::new(0, 0, 2, 1), Blocks::Octants);
        assert_eq!((buf[(0, 0)].symbol(), buf[(0, 0)].bg), (" ", Color::Reset));
        assert_eq!((buf[(1, 0)].symbol(), buf[(1, 0)].fg, buf[(1, 0)].bg), ("\u{1CEA8}", Color::Rgb(255, 255, 255), Color::Reset));
    }

    #[test]
    fn the_ground_is_never_painted() {
        // mostly drawn on, the ground the smaller side
        let mut c = Canvas::new(1, 1, rgb(0x101010));
        c.fill(|_, y| if y == 0 { rgb(0x101010) } else { [1.0; 3] });
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        c.render(&mut buf, Rect::new(0, 0, 1, 1), Blocks::Octants);
        assert_eq!((buf[(0, 0)].symbol(), buf[(0, 0)].fg, buf[(0, 0)].bg), ("▆", Color::Rgb(255, 255, 255), Color::Reset));
    }

    #[test]
    fn drawing_off_the_edge_is_fine() {
        let mut c = Canvas::new(3, 2, [0.0; 3]);
        c.line((-20.0, -9.0), (90.0, 44.0), [1.0; 3], 1.0);
        c.dot(6.0, -2.0, 5.0, [1.0; 3], 1.0);
        c.over(i32::MAX, i32::MIN, [1.0; 3], 1.0);
        c.render(&mut Buffer::empty(Rect::new(0, 0, 2, 9)), Rect::new(1, 1, 50, 50), Blocks::Halves);
    }
}
