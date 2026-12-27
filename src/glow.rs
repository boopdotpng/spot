// The cover's light behind the deck, as a picture under the text (kitty graphics below the
// letters), so it fades by the pixel and has no edges. Cells can't do that: each is one flat
// color behind its letter, and a fade a few rows tall shows as bands. Terminals without it get
// the cells (deck.rs). Sent once a song, and a few times more while the colors turn.

use std::io::{self, Write};

use ratatui::layout::Rect;

use crate::{canvas::{Rgb, blend}, scenes::Palette, *};

/// Our picture's id; ratatui-image picks its own at random from all of u32.
const ID: u32 = 7;
/// Pixels to a cell, across and down: the terminal smooths it up to size.
const PX: (usize, usize) = (4, 8);
/// Rows it reaches past the deck, behind what's under it.
const BELOW: u16 = 6;
/// How often it's sent while the colors turn.
const STEP: Duration = Duration::from_millis(70);

/// Where the light falls, and from which cover.
#[derive(Clone, Copy, PartialEq)]
pub struct Lit {
    pub deck: Rect,
    pub cover: Rect,
}

type Look = (Lit, [[u8; 3]; 3]);

#[derive(Default)]
pub struct Glow {
    /// The terminal can: it speaks kitty graphics, in 24-bit color.
    pub able: bool,
    /// Set by the deck as it's drawn; none when it isn't on screen.
    pub lit: Option<Lit>,
    shown: Option<(Look, Instant)>,
}

impl Glow {
    /// The screen was cleared, and the picture with it.
    pub fn again(&mut self) {
        self.shown = None;
    }

    /// Bring the terminal's picture up to date with what the frame asked for. `turning`: the
    /// colors are between two songs', so another is coming.
    pub fn send(&mut self, out: &mut impl Write, p: &Palette, screen: Rect, turning: bool) -> io::Result<()> {
        let Some(lit) = self.lit.take().filter(|_| self.able) else {
            if self.shown.take().is_some() {
                write!(out, "\x1b_Ga=d,d=I,i={ID},q=2\x1b\\")?;
            }
            return Ok(());
        };
        let look = (lit, [p.lights[0], p.lights[1], p.ground].map(|c| c.map(|v| (v * 255.0) as u8)));
        if self.shown.as_ref().is_some_and(|(s, at)| *s == look || turning && s.0 == lit && at.elapsed() < STEP) {
            return Ok(());
        }
        let rows = (lit.deck.height + BELOW).min(screen.bottom().saturating_sub(lit.deck.y));
        let (w, h) = (lit.deck.width as usize * PX.0, rows as usize * PX.1);
        let data = base64(&picture(p, &lit, w, h));
        write!(out, "\x1b[{};{}H", lit.deck.y + 1, lit.deck.x + 1)?;
        // under the letters, and under the covers (which sit at -1)
        let mut head = format!("a=T,f=32,s={w},v={h},i={ID},p=1,c={},r={rows},z=-2,C=1,q=2,", lit.deck.width);
        let mut chunks = data.chunks(4096).peekable();
        while let Some(chunk) = chunks.next() {
            write!(out, "\x1b_G{head}m={};", u8::from(chunks.peek().is_some()))?;
            out.write_all(chunk)?;
            out.write_all(b"\x1b\\")?;
            head = String::new();
        }
        self.shown = Some((look, Instant::now()));
        Ok(())
    }
}

/// How bright the light is, 0..1, at `x`, `y` (in rows, the picture `w` by `h` of them).
fn falloff(x: f32, y: f32, (cx, cy): (f32, f32), w: f32, h: f32) -> f32 {
    let ease = |v: f32| { let v = v.clamp(0.0, 1.0); v * v * (3.0 - 2.0 * v) };
    // a wide pool of it around the cover, out before it reaches any side
    let (dx, dy) = ((x - cx) / (w * 0.36), (y - cy) / (h * 0.42));
    (-(dx * dx + dy * dy)).exp() * ease(y / 3.5) * ease((h - y) / (h * 0.5)) * ease(x / 3.0) * ease((w - x) / (w * 0.3))
}

fn picture(p: &Palette, lit: &Lit, w: usize, h: usize) -> Vec<u8> {
    let most = if p.light { 0.34 } else { 0.46 };
    // in rows both ways, a cell being about half as wide as it's tall
    let unit = PX.1 as f32;
    let mid = |at: u16, from: u16, len: u16| (at - from) as f32 + len as f32 / 2.0;
    let center = (mid(lit.cover.x, lit.deck.x, lit.cover.width) / 2.0, mid(lit.cover.y, lit.deck.y, lit.cover.height));
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = ((x as f32 + 0.5) / unit, (y as f32 + 0.5) / unit);
            let c: Rgb = blend(p.lights[0], p.lights[1], (x as f32 / w as f32 * 1.6).min(1.0));
            // a little noise under a level's worth, so the steps between levels don't line up
            let n = ((x * 73 + y * 151 + x * y * 7) % 64) as f32 / 64.0;
            let a = most * falloff(u, v, center, w as f32 / unit, h as f32 / unit) * 255.0 + n * 0.98;
            out.extend(c.map(|v| (v * 255.0) as u8));
            out.push(a as u8);
        }
    }
    out
}

fn base64(data: &[u8]) -> Vec<u8> {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i)) as usize & 63] } else { b'=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads() {
        for (s, b) in [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64(s.as_bytes()), b.as_bytes());
        }
    }

    #[test]
    fn the_light_has_no_edges() {
        let (w, h) = (65.0, 17.0);
        let at = |x, y| falloff(x, y, (5.0, 5.5), w, h);
        assert!(at(8.0, 5.5) > 0.7);
        for i in 0..65 {
            assert!(at(i as f32, 0.05) < 0.005 && at(i as f32, h - 0.05) < 0.005);
        }
        for i in 0..17 {
            assert!(at(0.05, i as f32) < 0.005 && at(w - 0.05, i as f32) < 0.005);
        }
    }

    #[test]
    fn sent_once_then_taken_away() {
        let lit = Lit { deck: Rect::new(0, 0, 60, 11), cover: Rect::new(2, 1, 18, 9) };
        let p = Palette { ground: [0.1; 3], lights: [[0.5; 3]; 5], ink: [1.0; 3], light: false };
        let mut g = Glow { able: true, ..Default::default() };
        let mut frame = |lit| {
            let mut out = vec![];
            g.lit = lit;
            g.send(&mut out, &p, Rect::new(0, 0, 60, 30), false).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert!(frame(Some(lit)).contains("a=T"));
        assert!(frame(Some(lit)).is_empty());
        assert!(frame(None).contains("a=d"));
        assert!(frame(None).is_empty());
    }
}
