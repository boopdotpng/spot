// What's being heard, for the visuals: the audio thread leaves the samples it plays in a ring
// (only while someone's looking), and an Ear reads the latest of them as frequency bands, a wave
// and a beat. Nothing here can hold up the audio: the ring is written without waiting on anyone.

use std::{
    f32::consts::PI,
    sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed},
    time::Instant,
};

/// Samples kept, left and right alternating: 8192 frames, about 190 ms.
const RING: usize = 16384;
static SAMPLES: [AtomicU32; RING] = [const { AtomicU32::new(0) }; RING];
/// How many samples have ever been written.
static HEAD: AtomicUsize = AtomicUsize::new(0);
/// Ears open; with none, the audio thread skips the ring.
static EARS: AtomicUsize = AtomicUsize::new(0);

/// One sample as it's played (audio thread, the only writer).
pub fn push(sample: f32) {
    if EARS.load(Relaxed) == 0 {
        return;
    }
    let at = HEAD.load(Relaxed);
    SAMPLES[at % RING].store(sample.to_bits(), Relaxed);
    HEAD.store(at.wrapping_add(1), Relaxed);
}

pub const BANDS: usize = 48;
/// Points in the wave.
pub const WAVE: usize = 512;
const FFT: usize = 2048;

/// What it sounds like now. Levels are 0..1, scaled to the song's own loudness, so a quiet song
/// (or a low volume) moves as much as a loud one.
#[derive(Clone)]
pub struct Sound {
    /// Low to high (40 Hz to 16 kHz), evenly spaced to the ear; quick to rise, slow to fall.
    pub bands: [f32; BANDS],
    /// The last few ms, left and right, each -1..1, starting where the wave crosses zero going
    /// up, so it holds still from frame to frame.
    pub wave: Vec<(f32, f32)>,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// Overall loudness.
    pub level: f32,
    /// Loudness as played, not scaled to the song: RMS, 1 the loudest there is.
    pub rms: f32,
    /// 1 as a beat lands, falling to 0 over about a third of a second.
    pub beat: f32,
    /// Beats so far: changes when one lands.
    pub beats: u64,
}

impl Default for Sound {
    fn default() -> Self {
        Sound { bands: [0.0; BANDS], wave: vec![(0.0, 0.0); WAVE], bass: 0.0, mid: 0.0, treble: 0.0, level: 0.0, rms: 0.0, beat: 0.0, beats: 0 }
    }
}

/// A listener. `listen` as often as there's a frame to draw.
pub struct Ear {
    sound: Sound,
    head: usize,
    at: Instant,
    peak: f32,      // the loudest band lately, which the bands are scaled to
    wave_peak: f32, // likewise the wave's
    flux: f32,      // the usual rise in the bass between looks
    low: f32,       // the bass at the last look, unsmoothed
    since_beat: f32,
}

impl Default for Ear {
    fn default() -> Self {
        EARS.fetch_add(1, Relaxed);
        Ear { sound: Sound::default(), head: HEAD.load(Relaxed), at: Instant::now(), peak: 1e-3, wave_peak: 1e-2, flux: 0.0, low: 0.0, since_beat: 1.0 }
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        EARS.fetch_sub(1, Relaxed);
    }
}

impl Ear {
    pub fn listen(&mut self) -> &Sound {
        let dt = self.at.elapsed().as_secs_f32().clamp(0.001, 0.25);
        self.at = Instant::now();
        let head = HEAD.load(Relaxed);
        let moving = head != self.head;
        self.head = head;
        let mut frames = [(0f32, 0f32); FFT];
        if moving {
            let start = (head & !1).wrapping_sub(FFT * 2);
            for (i, f) in frames.iter_mut().enumerate() {
                let s = |k: usize| f32::from_bits(SAMPLES[start.wrapping_add(k) % RING].load(Relaxed));
                *f = (s(i * 2), s(i * 2 + 1));
            }
        }
        self.hear(&frames, dt);
        &self.sound
    }

    /// Bring the sound up to date with the latest frames (silence when paused).
    fn hear(&mut self, frames: &[(f32, f32); FFT], dt: f32) {
        let mut re = [0f32; FFT];
        let mut im = [0f32; FFT];
        for (i, &(l, r)) in frames.iter().enumerate() {
            let window = 0.5 - 0.5 * (2.0 * PI * i as f32 / FFT as f32).cos();
            re[i] = (l + r) * 0.5 * window;
        }
        fft(&mut re, &mut im);
        let mag = |k: usize| (re[k] * re[k] + im[k] * im[k]).sqrt() / (FFT as f32 / 4.0);
        let hz = |b: f32| 40.0 * (16000f32 / 40.0).powf(b / BANDS as f32);
        let bin = |f: f32| f * FFT as f32 / 44100.0;
        let mut raw = [0f32; BANDS];
        for (b, out) in raw.iter_mut().enumerate() {
            let (lo, hi) = (bin(hz(b as f32)), bin(hz(b as f32 + 1.0)));
            // low bands are narrower than a bin: read between bins, so neighbours differ
            let v = if hi - lo < 1.5 {
                let c = (lo + hi) / 2.0;
                let k = c.floor();
                mag(k as usize) * (1.0 - (c - k)) + mag(k as usize + 1) * (c - k)
            } else {
                (lo.round() as usize..(hi.round() as usize).min(FFT / 2)).map(mag).fold(0.0, f32::max)
            };
            // music falls off toward the treble: lift it, so the whole range moves
            *out = v * (1.0 + 7.0 * (b as f32 / BANDS as f32).powi(2));
        }
        let loudest = raw.iter().copied().fold(0.0, f32::max);
        // rises at once, forgets over several seconds
        self.peak = loudest.max(self.peak * (-dt / 6.0).exp()).max(1e-4);
        let s = &mut self.sound;
        for (now, raw) in s.bands.iter_mut().zip(raw) {
            let to = (raw / self.peak).powf(0.6).min(1.0);
            let speed = if to > *now { 40.0 } else { 7.0 };
            *now += (to - *now) * (1.0 - (-speed * dt).exp());
            if *now < 1e-3 { *now = 0.0; }
        }
        let mean = |r: std::ops::Range<usize>| s.bands[r.clone()].iter().sum::<f32>() / r.len() as f32;
        (s.bass, s.mid, s.treble, s.level) = (mean(0..11), mean(11..30), mean(30..BANDS), mean(0..BANDS));

        // a beat: the bass rising well faster than it usually does
        let low = (raw[..10].iter().sum::<f32>() / 10.0 / self.peak).sqrt();
        let rise = (low - self.low).max(0.0);
        self.low = low;
        self.since_beat += dt;
        if rise > 0.06 && rise > self.flux * 2.2 && self.since_beat > 0.22 {
            s.beat = 1.0;
            s.beats += 1;
            self.since_beat = 0.0;
        } else {
            s.beat *= (-dt * 8.0).exp();
        }
        self.flux += (rise - self.flux) * (1.0 - (-dt * 3.0).exp());

        s.rms = (frames.iter().map(|&(l, r)| (l * l + r * r) / 2.0).sum::<f32>() / FFT as f32).sqrt();
        let loud = frames.iter().fold(0f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()));
        self.wave_peak = loud.max(self.wave_peak * (-dt / 4.0).exp()).max(1e-3);
        let up = |i: &usize| frames[i - 1].0 + frames[i - 1].1 < 0.0 && frames[*i].0 + frames[*i].1 >= 0.0;
        let from = (1..FFT - WAVE).rev().find(up).unwrap_or(FFT - WAVE);
        for (w, &(l, r)) in s.wave.iter_mut().zip(&frames[from..]) {
            *w = (l / self.wave_peak, r / self.wave_peak);
        }
    }

    #[cfg(test)]
    fn hears(&mut self, tone: impl Fn(f32) -> f32, dt: f32) -> &Sound {
        let mut frames = [(0.0, 0.0); FFT];
        for (i, f) in frames.iter_mut().enumerate() {
            let s = tone(i as f32 / 44100.0);
            *f = (s, s);
        }
        self.hear(&frames, dt);
        &self.sound
    }
}

/// In-place radix-2 FFT.
fn fft(re: &mut [f32; FFT], im: &mut [f32; FFT]) {
    let bits = FFT.trailing_zeros();
    for i in 0..FFT {
        let j = (i as u32).reverse_bits() >> (32 - bits);
        if (i as u32) < j {
            re.swap(i, j as usize);
            im.swap(i, j as usize);
        }
    }
    let mut len = 2;
    while len <= FFT {
        let (ws, wc) = (-2.0 * PI / len as f32).sin_cos();
        for start in (0..FFT).step_by(len) {
            let (mut cr, mut ci) = (1f32, 0f32);
            for k in start..start + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * cr - im[m] * ci, re[m] * ci + im[m] * cr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_own_band() {
        for (hz, low, high) in [(60.0, 0, 8), (1000.0, 22, 30), (9000.0, 40, 47)] {
            let mut ear = Ear::default();
            let mut s = Sound::default();
            for _ in 0..20 {
                s = ear.hears(|t| (2.0 * PI * hz * t).sin() * 0.3, 0.033).clone();
            }
            let top = (0..BANDS).max_by(|&a, &b| s.bands[a].total_cmp(&s.bands[b])).unwrap();
            assert!((low..=high).contains(&top), "{hz} Hz is in band {top}");
            assert!(s.bands[top] > 0.9);
        }
    }

    #[test]
    fn quiet_songs_move_as_much_as_loud_ones() {
        let level = |gain: f32| {
            let mut ear = Ear::default();
            (0..200).map(|_| ear.hears(|t| (2.0 * PI * 200.0 * t).sin() * gain, 0.033).level).last().unwrap()
        };
        assert!((level(0.5) - level(0.02)).abs() < 0.05);
    }

    #[test]
    fn kicks_are_beats_and_silence_settles() {
        let mut ear = Ear::default();
        for frame in 0..120 {
            let on = frame % 15 < 4;
            ear.hears(|t| if on { (2.0 * PI * 55.0 * t).sin() * 0.8 } else { (2.0 * PI * 55.0 * t).sin() * 0.05 }, 0.033);
        }
        assert!((6..=9).contains(&ear.sound.beats), "{} beats", ear.sound.beats);
        for _ in 0..120 {
            ear.hears(|_| 0.0, 0.033);
        }
        assert_eq!(ear.sound.level, 0.0);
        assert!(ear.sound.beat < 0.01);
    }
}
