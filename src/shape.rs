// A song's shape: how loud each part of it was, noted as it's heard with the TUI open. The seek
// bar draws it, so a song you've played before shows its whole waveform, and a new one's fills in
// behind the playhead. Kept in ~/.cache/spot/shapes, a few hundred bytes a song.

use crate::*;

/// Parts a song is divided into.
pub const PARTS: usize = 240;

#[derive(Clone)]
pub struct Shape {
    pub uri: String,
    /// Loudness of each part, 1..255; 0 where it hasn't been heard.
    parts: Vec<u8>,
    dirty: bool,
}

fn path(uri: &str) -> PathBuf {
    cache_dir().join("shapes").join(uri_key(uri))
}

impl Shape {
    pub fn load(uri: &str) -> Shape {
        let parts = fs::read(path(uri)).ok().filter(|p| p.len() == PARTS).unwrap_or_else(|| vec![0; PARTS]);
        Shape { uri: uri.into(), parts, dirty: false }
    }

    /// `rms` was heard at `at` (0..1 through the song).
    pub fn note(&mut self, at: f32, rms: f32) {
        if rms < 1e-4 || !(0.0..1.0).contains(&at) {
            return;
        }
        // about how loud it sounds: -48 dB is the floor
        let v = (((20.0 * rms.log10() + 48.0) / 48.0).clamp(0.0, 1.0) * 254.0) as u8 + 1;
        let p = &mut self.parts[(at * PARTS as f32) as usize];
        // a part's first look counts most, later ones settle it
        *p = if *p == 0 { v } else { ((*p as u16 * 7 + v as u16) / 8).max(1) as u8 };
        self.dirty = true;
    }

    /// The loudness at `at`, 0..1 against the song's own range; None where it's not been heard.
    pub fn at(&self, at: f32) -> Option<f32> {
        let x = at.clamp(0.0, 1.0) * (PARTS - 1) as f32;
        let (i, j) = (x as usize, (x as usize + 1).min(PARTS - 1));
        let (a, b) = (self.parts[i], self.parts[j]);
        let v = match (a, b) {
            (0, 0) => return None,
            (0, v) | (v, 0) => v as f32,
            (a, b) => a as f32 + (b as f32 - a as f32) * x.fract(),
        };
        let (lo, hi) = self.parts.iter().filter(|&&p| p > 0).fold((255u8, 0u8), |(l, h), &p| (l.min(p), h.max(p)));
        // a flat song still reads as loud, not as empty
        let (lo, hi) = (lo as f32 - 40.0, hi as f32);
        Some(((v - lo) / (hi - lo).max(1.0)).clamp(0.05, 1.0).powf(1.6))
    }

    pub fn save(&mut self) {
        if std::mem::take(&mut self.dirty) {
            let p = path(&self.uri);
            let _ = fs::create_dir_all(p.parent().expect("in shapes"));
            let _ = fs::write(p, &self.parts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_heard_has_a_shape() {
        let mut s = Shape { uri: String::new(), parts: vec![0; PARTS], dirty: false };
        for i in 0..PARTS / 2 {
            s.note(i as f32 / PARTS as f32, if i < 60 { 0.02 } else { 0.4 });
        }
        s.note(1.0, 0.5); // the very end, and past it, are nothing
        s.note(f32::NAN, 0.5);
        assert!(s.at(0.1).unwrap() < s.at(0.4).unwrap());
        assert_eq!(s.at(0.8), None);
    }
}
