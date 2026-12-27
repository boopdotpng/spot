// Lettering: text set by CoreText in the system font, as coverage to ink onto a canvas, so a
// song's title can be drawn as large as the screen allows. CoreText finds a font for any script
// and shapes and breaks it; what's here fits it to big, coarse pixels.
//
// An octant cell has only two colors, so a blurred edge there is a smudge. Sizes are rounded so
// capitals are a whole number of pixels tall, the weight is nudged so upright strokes are a whole
// number wide, and letters are moved the fraction of a pixel that puts their left edges on one.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use crate::canvas::Mask;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Weight {
    Regular,
    Bold,
    Black,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Face {
    /// How tall the capitals are, in canvas pixels (rounded to a whole one). Under 6 or so
    /// nothing's readable; 8 is a good least.
    pub size: f32,
    pub weight: Weight,
}

impl Face {
    fn cap(self) -> usize {
        self.size.round().clamp(4.0, 400.0) as usize
    }
}

/// One line, trimmed to its ink, ending in … if it would be wider than `max_w`. None if there's
/// nothing to see (or no CoreText).
pub fn letter(text: &str, face: Face, max_w: usize) -> Option<Arc<Mask>> {
    cached(Ask { text: text.into(), kind: Kind::Letter, weight: face.weight, cap: face.cap(), max_w, max: 1 }).first().cloned()
}

/// `text` over as many lines as it needs, up to `max_lines` (then …), broken where its language
/// allows and about even in length. The masks are all as tall, with the baseline in the same
/// row, so stacking them at any even step sets them right. One line at a steady height (`letter`'s
/// depends on its letters) is this with `max_lines` 1.
pub fn block(text: &str, face: Face, max_w: usize, max_lines: usize) -> Vec<Arc<Mask>> {
    cached(Ask { text: text.into(), kind: Kind::Block, weight: face.weight, cap: face.cap(), max_w, max: max_lines })
}

/// One line at the largest size that fits, trimmed to its ink. What wouldn't fit even at the
/// smallest readable size ends in ….
pub fn fitted(text: &str, weight: Weight, max_w: usize, max_h: usize) -> Option<Arc<Mask>> {
    cached(Ask { text: text.into(), kind: Kind::Fitted, weight, cap: 0, max_w, max: max_h }).first().cloned()
}

/// `block` at the largest size where up to `max_lines` lines, `gap` pixels apart, fit whole:
/// a few long words on one line, or more of them larger on two or three.
pub fn fitted_block(text: &str, weight: Weight, max_w: usize, max_h: usize, max_lines: usize, gap: usize) -> Vec<Arc<Mask>> {
    cached(Ask { text: text.into(), kind: Kind::FittedBlock { lines: max_lines, gap }, weight, cap: 0, max_w, max: max_h })
}

/// The smallest capitals the fitted ones will go down to.
const SMALLEST: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Letter,
    Block,
    Fitted,
    FittedBlock { lines: usize, gap: usize },
}

/// What was asked for: the cache's key.
#[derive(Clone, PartialEq)]
struct Ask {
    text: String,
    kind: Kind,
    weight: Weight,
    cap: usize,
    max_w: usize,
    max: usize, // lines, or for the fitted ones the height
}

type Lines = Vec<Arc<Mask>>;

/// What was drawn lately, the latest last. A frame asks for the same few lines over and over, and
/// setting them takes from a tenth of a millisecond to a few (a new size, or finding one).
static DRAWN: Mutex<VecDeque<(Ask, Lines)>> = Mutex::new(VecDeque::new());
/// Enough for a screen of lyrics at a couple of sizes each,
const KEPT: usize = 64;
/// and in pixels, 4 bytes each, for a very large terminal.
const KEPT_PIXELS: usize = 1 << 20;

fn cached(ask: Ask) -> Lines {
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = drawn.iter().rposition(|(a, _)| *a == ask) {
        let hit = drawn.remove(i).expect("just found");
        let lines = hit.1.clone();
        drawn.push_back(hit);
        return lines;
    }
    let lines: Lines = set(&ask).into_iter().map(Arc::new).collect();
    drawn.push_back((ask, lines.clone()));
    let pixels = |d: &VecDeque<(Ask, Lines)>| d.iter().flat_map(|(_, l)| l.iter()).map(|m| m.ink.len()).sum::<usize>();
    while drawn.len() > 1 && (drawn.len() > KEPT || pixels(&drawn) > KEPT_PIXELS) {
        drawn.pop_front();
    }
    lines
}

fn set(ask: &Ask) -> Vec<Mask> {
    // a line break in a title is only a space here
    let text = ask.text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if text.is_empty() || ask.max_w == 0 || ask.max == 0 {
        return vec![];
    }
    #[cfg(target_os = "macos")]
    return mac::set(&text, ask).unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    vec![]
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{cell::RefCell, collections::HashMap, ffi::c_void, ptr::{NonNull, null}};

    use objc2_core_foundation::{CFArray, CFAttributedString, CFBoolean, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint, CGRect};
    use unicode_segmentation::UnicodeSegmentation;

    use super::{Ask, Kind, SMALLEST, Weight};
    use crate::canvas::Mask;

    // The calls used here, declared by hand: the whole of CoreText's and CoreGraphics' bindings
    // are a lot to build for them. Their own types are all CFTypes here.
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTFontAttributeName: &'static CFString;
        static kCTKernAttributeName: &'static CFString;
        static kCTForegroundColorFromContextAttributeName: &'static CFString;
        static kCTFontTraitsAttribute: &'static CFString;
        static kCTFontWeightTrait: &'static CFString;

        fn CTFontCreateUIFontForLanguage(kind: u32, size: f64, language: *const CFString) -> Option<NonNull<CFType>>;
        fn CTFontDescriptorCreateWithAttributes(attributes: &CFDictionary) -> Option<NonNull<CFType>>;
        fn CTFontCreateCopyWithAttributes(font: &CFType, size: f64, matrix: *const c_void, attributes: &CFType) -> Option<NonNull<CFType>>;
        fn CTFontGetCapHeight(font: &CFType) -> f64;
        fn CTFontGetGlyphsForCharacters(font: &CFType, utf16: *const u16, glyphs: *mut u16, n: isize) -> bool;
        fn CTFontGetBoundingRectsForGlyphs(font: &CFType, orientation: u32, glyphs: *const u16, rects: *mut CGRect, n: isize) -> CGRect;
        fn CTFontDrawGlyphs(font: &CFType, glyphs: *const u16, positions: *const CGPoint, n: usize, context: &CFType);
        fn CTTypesetterCreateWithAttributedString(s: &CFAttributedString) -> Option<NonNull<CFType>>;
        fn CTTypesetterSuggestLineBreak(t: &CFType, start: isize, width: f64) -> isize;
        fn CTTypesetterCreateLine(t: &CFType, range: CFRange) -> Option<NonNull<CFType>>;
        fn CTLineCreateTruncatedLine(line: &CFType, width: f64, end: u32, token: &CFType) -> Option<NonNull<CFType>>;
        fn CTLineGetGlyphRuns(line: &CFType) -> Option<NonNull<CFArray<CFType>>>;
        fn CTRunGetGlyphCount(run: &CFType) -> isize;
        fn CTRunGetGlyphs(run: &CFType, range: CFRange, glyphs: *mut u16);
        fn CTRunGetPositions(run: &CFType, range: CFRange, positions: *mut CGPoint);
        fn CTRunGetAttributes(run: &CFType) -> Option<NonNull<CFDictionary<CFString, CFType>>>;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceGray() -> Option<NonNull<CFType>>;
        fn CGBitmapContextCreate(data: *mut u8, w: usize, h: usize, bits: usize, row: usize, space: &CFType, info: u32) -> Option<NonNull<CFType>>;
        fn CGContextSetGrayFillColor(c: &CFType, gray: f64, alpha: f64);
        fn CGContextSetShouldSmoothFonts(c: &CFType, on: bool);
    }

    const SYSTEM_FONT: u32 = 2;
    const HORIZONTAL: u32 = 1;
    const TRUNCATE_END: u32 = 1;
    const WHOLE: CFRange = CFRange { location: 0, length: 0 };

    /// CoreFoundation's create rule: what a Create function returns is ours to release.
    fn owned(p: Option<NonNull<CFType>>) -> Option<CFRetained<CFType>> {
        p.map(|p| unsafe { CFRetained::from_raw(p) })
    }

    /// The system font with capitals `cap` tall, at a weight trait of -1 to 1.
    fn system_font(cap: usize, weight: f64) -> Option<CFRetained<CFType>> {
        unsafe {
            let system = owned(CTFontCreateUIFontForLanguage(SYSTEM_FONT, 32.0, null()))?;
            let traits = CFDictionary::from_slices(&[kCTFontWeightTrait], &[&*CFNumber::new_f64(weight)]);
            let attributes = CFDictionary::from_slices(&[kCTFontTraitsAttribute], &[&*traits]);
            let weighted = owned(CTFontDescriptorCreateWithAttributes(attributes.as_opaque()))?;
            owned(CTFontCreateCopyWithAttributes(&system, 32.0 * cap as f64 / CTFontGetCapHeight(&system), null(), &weighted))
        }
    }

    /// How wide an upright stroke is, in pixels: an l's.
    fn stem(font: &CFType) -> f64 {
        let mut glyph = 0;
        let l = b'l' as u16;
        unsafe {
            CTFontGetGlyphsForCharacters(font, &l, &mut glyph, 1);
            CTFontGetBoundingRectsForGlyphs(font, HORIZONTAL, &glyph, std::ptr::null_mut(), 1).size.width
        }
    }

    /// The font at the nearest weight whose upright strokes are whole pixels wide: with their
    /// left edges on whole pixels too (`place`), they've no grey edges, and are all as heavy.
    fn font(weight: Weight, cap: usize) -> Option<CFRetained<CFType>> {
        type Fonts = HashMap<(Weight, usize), CFRetained<CFType>>;
        thread_local!(static FONTS: RefCell<Fonts> = RefCell::default());
        let key = (weight, cap);
        if let Some(f) = FONTS.with_borrow(|f| f.get(&key).cloned()) {
            return Some(f);
        }
        const BLACK: f64 = 0.62;
        let nominal = match weight {
            Weight::Regular => 0.0,
            Weight::Bold => 0.4,
            Weight::Black => BLACK,
        };
        let mut best = system_font(cap, nominal)?;
        let want = stem(&best).round().max(1.0);
        // past this a fraction of a pixel of weight doesn't show
        if cap <= 40 {
            let (mut lo, mut hi) = (-0.4, BLACK);
            for _ in 0..7 {
                let mid = (lo + hi) / 2.0;
                if stem(&*system_font(cap, mid)?) < want { lo = mid } else { hi = mid }
            }
            best = system_font(cap, hi)?;
        }
        FONTS.with_borrow_mut(|f| {
            if f.len() >= 64 {
                f.clear();
            }
            f.insert(key, best.clone());
        });
        Some(best)
    }

    /// Scripts whose letters join or stack, where one can't be moved without its neighbors.
    fn joined(text: &str) -> bool {
        text.chars().any(|c| matches!(c as u32, 0x0590..0x1100 | 0x1700..0x1E00 | 0xA800..0xAC00 | 0xFB1D..0xFE00 | 0xFE70..0xFF00 | 0x10800..0x12000))
    }

    /// Text in a font, ready to break into lines.
    struct Text {
        typesetter: CFRetained<CFType>,
        ellipsis: CFRetained<CFType>,
        /// Where a word may end, in UTF-16 units, the last the text's length. A break anywhere
        /// else is through one.
        ends: Vec<isize>,
        cap: usize,
        joined: bool,
    }

    /// Glyphs of one font, and where each goes.
    struct Run {
        font: CFRetained<CFType>,
        glyphs: Vec<u16>,
        at: Vec<CGPoint>,
    }

    /// A line as it's drawn, and where its ink is: from its start on the baseline, up positive.
    struct Line {
        runs: Vec<Run>,
        left: f64,
        right: f64,
        top: f64,
        bottom: f64,
    }

    impl Line {
        fn width(&self) -> usize {
            (self.right - self.left - 0.2).ceil().max(0.0) as usize
        }

        /// The rows it takes above the baseline and below it.
        fn rows(&self) -> (usize, usize) {
            // curves reach a little past the capitals and the baseline: not worth a faint row
            const HAIR: f64 = 0.3;
            ((self.top - HAIR).ceil().max(0.0) as usize, (-self.bottom - HAIR).ceil().max(0.0) as usize)
        }
    }

    impl Text {
        fn new(text: &str, weight: Weight, cap: usize) -> Option<Text> {
            let font = font(weight, cap)?;
            let joined = joined(text);
            // a little more space than the font has, so letters don't touch in so few pixels
            let kern = CFNumber::new_f64(if joined { 0.0 } else { cap as f64 * if cap < 20 { 0.04 } else { 0.02 } });
            let typesetter = |text: &str| unsafe {
                let attributes = CFDictionary::<CFString, CFType>::from_slices(
                    &[kCTFontAttributeName, kCTForegroundColorFromContextAttributeName, kCTKernAttributeName],
                    &[&*font, CFBoolean::new(true).as_ref(), (*kern).as_ref()],
                );
                let s = CFAttributedString::new(None, Some(&CFString::from_str(text)), Some(attributes.as_opaque()))?;
                owned(CTTypesetterCreateWithAttributedString(&s))
            };
            let mut at = 0;
            let ends = text.split_word_bounds().map(|w| { at += w.encode_utf16().count() as isize; at }).collect();
            let ellipsis = owned(unsafe { CTTypesetterCreateLine(&*typesetter("…")?, WHOLE) })?;
            Some(Text { typesetter: typesetter(text)?, ellipsis, ends, cap, joined })
        }

        fn len(&self) -> isize {
            *self.ends.last().expect("never empty")
        }

        fn part(&self, start: isize, end: isize) -> Option<CFRetained<CFType>> {
            owned(unsafe { CTTypesetterCreateLine(&self.typesetter, CFRange { location: start, length: end - start }) })
        }

        fn whole(&self) -> Option<Line> {
            self.place(&*self.part(0, self.len())?)
        }

        /// From `start` to the end, cut to `max_w` with ….
        fn cut(&self, start: isize, max_w: usize) -> Option<Line> {
            let part = self.part(start, self.len())?;
            let line = self.place(&part)?;
            if line.width() <= max_w {
                return Some(line);
            }
            // CoreText measures by advances, before `place` moves anything: the ink can come out
            // a pixel or two wider
            (0..4).find_map(|less| {
                let cut = owned(unsafe { CTLineCreateTruncatedLine(&part, max_w as f64 - less as f64, TRUNCATE_END, &self.ellipsis) })?;
                self.place(&cut).filter(|l| l.width() <= max_w)
            })
        }

        /// Where each line ends, `width` wide, and how many breaks fall inside a word.
        fn breaks(&self, width: f64, max_lines: usize) -> (Vec<isize>, usize) {
            let (mut ends, mut at) = (vec![], 0);
            while at < self.len() && ends.len() <= max_lines {
                at += unsafe { CTTypesetterSuggestLineBreak(&self.typesetter, at, width) }.max(1);
                ends.push(at);
            }
            let inside = ends.iter().filter(|e| self.ends.binary_search(e).is_err()).count();
            (ends, inside)
        }

        /// Broken over at most `max_lines` lines. False if it was cut or a word split.
        fn lines(&self, max_w: usize, max_lines: usize) -> Option<(Vec<Line>, bool)> {
            let room = max_w as f64 - 1.0; // see `cut`
            let (mut ends, inside) = self.breaks(room, max_lines);
            let whole = inside == 0 && ends.len() <= max_lines;
            if ends.len() > max_lines {
                ends.truncate(max_lines - 1);
            } else if ends.len() > 1 {
                // the narrowest that takes no more lines, and splits no more words, is the most even
                let (mut lo, mut hi) = (room / ends.len() as f64 / 2.0, room);
                while hi - lo > 1.0 {
                    let mid = (lo + hi) / 2.0;
                    let (e, i) = self.breaks(mid, max_lines);
                    if e.len() <= ends.len() && i <= inside {
                        (ends, hi) = (e, mid);
                    } else {
                        lo = mid;
                    }
                }
            }
            let mut start = 0;
            let mut lines = vec![];
            for end in ends {
                lines.push(self.place(&*self.part(start, end)?)?);
                start = end;
            }
            if start < self.len() {
                lines.push(self.cut(start, max_w)?);
            }
            Some((lines, whole))
        }

        /// A line's glyphs, each moved so its left edge is on a whole pixel. None without ink.
        fn place(&self, line: &CFType) -> Option<Line> {
            let mut out = Line { runs: vec![], left: f64::MAX, right: f64::MIN, top: f64::MIN, bottom: f64::MAX };
            // how far the last glyph was moved, and where its ink ended
            let (mut moved, mut end) = (0.0, f64::MIN);
            let runs = unsafe { CTLineGetGlyphRuns(line)?.as_ref() };
            for run in runs.iter() {
                let n = unsafe { CTRunGetGlyphCount(&run) }.max(0) as usize;
                let (mut glyphs, mut at, mut rects) = (vec![0u16; n], vec![CGPoint::ZERO; n], vec![CGRect::ZERO; n]);
                // a run has its own font: the system's fallback for a script the font lacks
                let font = unsafe { CTRunGetAttributes(&run)?.as_ref().get(kCTFontAttributeName)? };
                unsafe {
                    CTRunGetGlyphs(&run, WHOLE, glyphs.as_mut_ptr());
                    CTRunGetPositions(&run, WHOLE, at.as_mut_ptr());
                    CTFontGetBoundingRectsForGlyphs(&font, HORIZONTAL, glyphs.as_ptr(), rects.as_mut_ptr(), n as isize);
                }
                for (at, r) in at.iter_mut().zip(&rects) {
                    if r.size.width <= 0.0 || r.size.height <= 0.0 {
                        moved = 0.0; // a space takes up what's owed
                        continue;
                    }
                    let left = at.x + r.origin.x;
                    // An accent on its letter moves with it. Else most of the last move is kept, so
                    // the gap between two letters stays near what it was, but moves don't add up.
                    if !self.joined && left >= end - self.cap as f64 * 0.15 {
                        moved = (left + moved * 0.7).round() - left;
                    }
                    end = left + r.size.width;
                    at.x += moved;
                    out.left = out.left.min(left + moved);
                    out.right = out.right.max(end + moved);
                    out.bottom = out.bottom.min(at.y + r.origin.y);
                    out.top = out.top.max(at.y + r.origin.y + r.size.height);
                }
                out.runs.push(Run { font, glyphs, at });
            }
            (out.right > out.left).then_some(out)
        }
    }

    /// A line's ink, `up` rows above the baseline and `down` below, as wide as it is.
    fn draw(line: &Line, up: usize, down: usize) -> Option<Mask> {
        let left = (line.left + 0.1).floor();
        let (w, h) = (line.width().max(1), up + down);
        if h == 0 || w * h > 1 << 24 {
            return None;
        }
        let mut gray = vec![0u8; w * h];
        unsafe {
            let c = owned(CGBitmapContextCreate(gray.as_mut_ptr(), w, h, 8, w, &*owned(CGColorSpaceCreateDeviceGray())?, 0))?;
            CGContextSetGrayFillColor(&c, 1.0, 1.0);
            CGContextSetShouldSmoothFonts(&c, false); // it thickens, unevenly
            for run in &line.runs {
                let at: Vec<_> = run.at.iter().map(|p| CGPoint { x: p.x - left, y: p.y + down as f64 }).collect();
                CTFontDrawGlyphs(&run.font, run.glyphs.as_ptr(), at.as_ptr(), at.len(), &c);
            }
        }
        // more contrast: a mostly covered pixel nearer full, a barely covered one nearer empty
        let curve = |v: u8| {
            let a = v as f32 / 255.0;
            a * a * (3.0 - 2.0 * a)
        };
        Some(Mask { w, h, ink: gray.into_iter().map(curve).collect() })
    }

    /// The rows above and below the baseline that hold all of `lines`, and never fewer than
    /// capitals and a g's tail take.
    fn tall(lines: &[Line], cap: usize) -> (usize, usize) {
        let tail = (cap as f64 * 0.28).round() as usize;
        lines.iter().map(Line::rows).fold((cap, tail), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    }

    /// The largest size up to `max` for which `fits` gives something, and that.
    fn largest<T>(max: usize, fits: impl Fn(usize) -> Option<T>) -> Option<(usize, T)> {
        let (mut lo, mut hi, mut best) = (SMALLEST, max, None);
        while lo <= hi {
            let mid = (lo + hi) / 2;
            match fits(mid) {
                Some(t) => (best, lo) = (Some((mid, t)), mid + 1),
                None => hi = mid - 1,
            }
        }
        best
    }

    /// Set what was asked for; None if nothing of it can be seen.
    pub fn set(text: &str, ask: &Ask) -> Option<Vec<Mask>> {
        let new = |cap| Text::new(text, ask.weight, cap);
        let one = |line: Line| {
            let (up, down) = line.rows();
            Some(vec![draw(&line, up, down)?])
        };
        let stacked = |lines: &[Line], cap| {
            let (up, down) = tall(lines, cap);
            lines.iter().map(|l| draw(l, up, down)).collect()
        };
        match ask.kind {
            Kind::Letter => one(new(ask.cap)?.cut(0, ask.max_w)?),
            Kind::Block => stacked(&new(ask.cap)?.lines(ask.max_w, ask.max)?.0, ask.cap),
            Kind::Fitted => {
                let fits = |cap| {
                    let line = new(cap)?.whole()?;
                    let (up, down) = line.rows();
                    (up + down <= ask.max && line.width() <= ask.max_w).then_some(line)
                };
                match largest(ask.max, fits) {
                    Some((_, line)) => one(line),
                    None => one(new(SMALLEST)?.cut(0, ask.max_w)?),
                }
            }
            Kind::FittedBlock { lines, gap } => {
                let fits = |cap| {
                    let (l, whole) = new(cap)?.lines(ask.max_w, lines)?;
                    let (up, down) = tall(&l, cap);
                    (whole && (up + down + gap) * l.len() <= ask.max + gap).then_some(l)
                };
                match largest(ask.max, fits) {
                    Some((cap, l)) => stacked(&l, cap),
                    None => stacked(&new(SMALLEST)?.lines(ask.max_w, lines)?.0, SMALLEST),
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const FACE: Face = Face { size: 12.0, weight: Weight::Black };
    const LONG: &str = "Paper boats go drifting under every bridge we ever painted";

    #[test]
    fn lines_fit_and_stack() {
        for text in [LONG, "雪の降る夜に古い手紙を読み返している", "رسالة قديمة من بيت بعيد جدا", "Wordsrunningtogetherwithoutanyspacesatall"] {
            let lines = block(text, FACE, 120, 9);
            assert!(lines.len() > 1, "{text}");
            assert!(lines.iter().all(|m| m.w <= 121 && m.h == lines[0].h && m.ink.len() == m.w * m.h), "{text}");
            let lines = fitted_block(text, Weight::Black, 200, 60, 3, 4);
            assert!((1..=3).contains(&lines.len()) && lines.iter().map(|m| m.h + 4).sum::<usize>() <= 64, "{text}");
        }
        assert_eq!(block(LONG, FACE, 120, 2).len(), 2);
    }

    #[test]
    fn one_line_is_cut_to_fit() {
        let (whole, cut) = (letter(LONG, FACE, 9999).unwrap(), letter(LONG, FACE, 100).unwrap());
        assert!(whole.w > 200 && cut.w <= 100 && cut.w > 70);
        let m = fitted("Boats", Weight::Black, 90, 40).unwrap();
        assert!(m.w <= 90 && m.w > 80 && m.h <= 40);
        assert_eq!(fitted("OAR", Weight::Black, 999, 20).unwrap().h, 20);
    }

    #[test]
    fn capitals_have_crisp_edges() {
        let m = letter("HILL", FACE, 999).unwrap();
        assert_eq!(m.h, 12);
        for x in 0..2 {
            assert!((0..12).all(|y| m.ink[y * m.w + x] > 0.95));
        }
    }

    #[test]
    fn nothing_to_draw_is_fine() {
        assert!(letter(" \n", FACE, 100).is_none());
        assert!(letter("a", FACE, 0).is_none());
        assert!(fitted("abc", Weight::Bold, 2, 2).is_none_or(|m| m.w <= 2));
        assert!(block("a", FACE, 100, 0).is_empty());
        let _ = (block("a b c", FACE, 1, 3), fitted_block("a b", Weight::Bold, 3, 1, 2, 9), letter("\u{200b}", FACE, 9), letter("🔥", FACE, 99));
    }

    #[test]
    fn asking_again_is_free() {
        let one = std::thread::spawn(|| letter("again", FACE, 100).unwrap()).join().unwrap();
        assert!(Arc::ptr_eq(&one, &letter("again", FACE, 100).unwrap()));
    }
}
