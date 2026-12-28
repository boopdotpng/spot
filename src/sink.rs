// The audio output: two decks mixed into one rodio stream, so pause / resume fades and
// crossfades between songs run per sample as they're heard. librespot's mixer scales samples
// when they're decoded, about half a second before they play, so fades there came late.

use std::{
    collections::VecDeque,
    f32::consts::FRAC_PI_2,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
    },
};

use librespot_playback::{
    NUM_CHANNELS, SAMPLE_RATE,
    audio_backend::{Sink, SinkError, SinkResult},
    convert::Converter,
    decoder::AudioPacket,
};

/// Fade out to a pause.
pub const OUT_MS: u32 = 120;
/// Fade back in on resume.
pub const IN_MS: u32 = 180;

/// Minimum crossfade ramp if the incoming track took most of the window to start.
const MIN_XFADE_SECS: f32 = 0.5;

/// One player's sample queue, written by its librespot thread and drained by the audio thread.
struct Deck {
    queue: Mutex<VecDeque<(u64, Vec<f32>)>>,
    queue_len: AtomicUsize,
    active_buf: AtomicBool,
    flushed: AtomicU64,
    playing: AtomicBool,
    fade_done: AtomicBool,
}

impl Deck {
    fn new() -> Arc<Deck> {
        Arc::new(Deck {
            queue: Mutex::new(VecDeque::new()),
            queue_len: AtomicUsize::new(0),
            active_buf: AtomicBool::new(false),
            flushed: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            fade_done: AtomicBool::new(false),
        })
    }

    fn is_drained(&self) -> bool {
        self.queue_len.load(Acquire) == 0 && !self.active_buf.load(Acquire)
    }

    fn flush(&self) {
        let mut q = self.queue.lock().unwrap();
        q.clear();
        self.queue_len.store(0, Release);
        self.flushed.fetch_add(1, Release);
        self.active_buf.store(false, Release);
    }

    fn push(&self, samples: Vec<f32>) {
        let mut q = self.queue.lock().unwrap();
        let epoch = self.flushed.load(Acquire);
        q.push_back((epoch, samples));
        self.queue_len.store(q.len(), Release);
    }

    fn pop(&self) -> Option<(u64, Vec<f32>)> {
        let mut q = self.queue.lock().unwrap();
        let pkt = q.pop_front();
        self.queue_len.store(q.len(), Release);
        pkt
    }
}

#[derive(Clone, Copy)]
enum MixCmd {
    Solo(usize),
    Crossfade { from: usize, to: usize, ms: u32 },
}

/// What the app and the audio thread share: master pause / resume fade, the two decks' queues,
/// and crossfade commands.
pub struct Fader {
    level: AtomicU32,  // f32 bits, 0..1 along the pause/resume fade; gain is its square
    target: AtomicU32, // f32 bits, 0 or 1
    step: AtomicU32,   // f32 bits, how far `level` moves per sample
    decks: [Arc<Deck>; 2],
    cmd_gen: AtomicU64,
    cmd: Mutex<Option<MixCmd>>,
}

impl Fader {
    pub fn new() -> Arc<Fader> {
        Arc::new(Fader {
            level: AtomicU32::new(1f32.to_bits()),
            target: AtomicU32::new(1f32.to_bits()),
            step: AtomicU32::new(1f32.to_bits()),
            decks: [Deck::new(), Deck::new()],
            cmd_gen: AtomicU64::new(0),
            cmd: Mutex::new(None),
        })
    }

    /// Fade master output to silence (`up` false) or full over `ms`, from wherever it is now.
    pub fn fade(&self, up: bool, ms: u32) {
        let samples = (ms as f32 * SAMPLE_RATE as f32 / 1000.0 * NUM_CHANNELS as f32).max(1.0);
        self.step.store((1.0 / samples).to_bits(), Relaxed);
        self.target.store(if up { 1f32 } else { 0f32 }.to_bits(), Relaxed);
    }

    /// A new track on `deck`: full volume at once, solo on `deck`, and if `deck` is paused, drop
    /// its buffered tail so the old track isn't heard when the new one starts.
    pub fn reset(&self, deck: usize) {
        self.target.store(1f32.to_bits(), Relaxed);
        self.level.store(1f32.to_bits(), Relaxed);
        if !self.decks[deck].playing.load(Relaxed) {
            self.decks[deck].flush();
        }
        self.set_solo(deck);
    }

    /// Equal-power crossfade from `from` to `to` over `ms`. `from` stays at full volume until
    /// `to` delivers its first audio frame, then both fade in lockstep.
    pub fn start_crossfade(&self, from: usize, to: usize, ms: u32) {
        self.decks[from].fade_done.store(false, Release);
        self.decks[to].fade_done.store(false, Release);
        self.send_cmd(MixCmd::Crossfade { from, to, ms });
    }

    /// Play only `deck` at full volume; the other deck is muted.
    pub fn set_solo(&self, deck: usize) {
        self.send_cmd(MixCmd::Solo(deck));
    }

    /// Drop any buffered samples on `deck` right away.
    pub fn flush(&self, deck: usize) {
        self.decks[deck].flush();
    }

    /// True once `deck`'s crossfade-out has reached silence.
    pub fn is_fade_done(&self, deck: usize) -> bool {
        self.decks[deck].fade_done.load(Acquire)
    }

    pub fn silent(&self) -> bool {
        f32::from_bits(self.target.load(Relaxed)) == 0.0
    }

    fn send_cmd(&self, cmd: MixCmd) {
        *self.cmd.lock().unwrap() = Some(cmd);
        self.cmd_gen.fetch_add(1, Release);
    }

    /// The next sample's master gain, moving the pause/resume fade along (audio thread).
    fn next_gain(&self) -> f32 {
        let (level, target) = (f32::from_bits(self.level.load(Relaxed)), f32::from_bits(self.target.load(Relaxed)));
        if level == target {
            return level * level;
        }
        let step = f32::from_bits(self.step.load(Relaxed));
        let level = if target > level { (level + step).min(target) } else { (level - step).max(target) };
        self.level.store(level.to_bits(), Relaxed);
        level * level
    }
}

/// One deck's reader state, owned exclusively by the audio thread.
struct Reader {
    samples: Vec<f32>,
    at: usize,
    epoch: u64,
}

impl Reader {
    fn new() -> Self {
        Reader { samples: Vec::new(), at: 0, epoch: 0 }
    }

    /// Pull one stereo frame `(L, R)` if the deck is playing and has samples queued.
    fn pull_frame(&mut self, deck: &Deck) -> Option<(f32, f32)> {
        if !deck.playing.load(Relaxed) {
            return None;
        }
        let l = self.pull_sample(deck)?;
        let r = self.pull_sample(deck).unwrap_or(l);
        Some((l, r))
    }

    fn pull_sample(&mut self, deck: &Deck) -> Option<f32> {
        loop {
            let cur_epoch = deck.flushed.load(Acquire);
            if self.at < self.samples.len() {
                if self.epoch != cur_epoch {
                    self.samples.clear();
                    self.at = 0;
                    deck.active_buf.store(false, Release);
                } else {
                    let s = self.samples[self.at];
                    self.at += 1;
                    if self.at >= self.samples.len() {
                        self.samples.clear();
                        self.at = 0;
                        deck.active_buf.store(false, Release);
                    }
                    return Some(s);
                }
            }
            let (epoch, samples) = deck.pop()?;
            if epoch != deck.flushed.load(Acquire) || samples.is_empty() {
                continue;
            }
            self.epoch = epoch;
            self.samples = samples;
            self.at = 0;
            deck.active_buf.store(true, Release);
        }
    }
}

#[derive(Clone, Copy)]
enum DeckGain {
    Full,
    Silent,
    /// Waiting for the incoming deck's first frame before fading out (counting played frames).
    WaitFadeOut { duration_frames: f32, waited_frames: f32 },
    /// Equal-power fade-out: gain = cos(t * pi/2) as t goes 0 -> 1.
    FadeOut { t: f32, step: f32 },
    /// Equal-power fade-in: gain = sin(t * pi/2) as t goes 0 -> 1.
    FadeIn { t: f32, step: f32, started: bool },
}

/// Single mixed stereo source fed to rodio's output mixer. Always stays attached, outputting
/// silence when idle (without pushing to `tap`) so both decks share one stream and one tap.
struct MixSource {
    fader: Arc<Fader>,
    readers: [Reader; 2],
    gains: [DeckGain; 2],
    cmd_gen: u64,
    /// Buffered right sample of the current stereo frame (None when idle/silent).
    pending_right: Option<f32>,
    /// Next channel to emit: false = Left, true = Right.
    right_ch: bool,
}

impl MixSource {
    fn new(fader: Arc<Fader>) -> Self {
        MixSource {
            fader,
            readers: [Reader::new(), Reader::new()],
            gains: [DeckGain::Full, DeckGain::Silent],
            cmd_gen: 0,
            pending_right: None,
            right_ch: false,
        }
    }

    fn apply_cmd(&mut self) {
        let epoch = self.fader.cmd_gen.load(Acquire);
        if epoch == self.cmd_gen {
            return;
        }
        self.cmd_gen = epoch;
        let Some(cmd) = *self.fader.cmd.lock().unwrap() else { return };
        match cmd {
            MixCmd::Solo(d) => {
                self.gains[d] = DeckGain::Full;
                self.gains[1 - d] = DeckGain::Silent;
            }
            MixCmd::Crossfade { from, to, ms } => {
                let frames = (ms as f32 * SAMPLE_RATE as f32 / 1000.0).max(1.0);
                self.gains[from] = DeckGain::WaitFadeOut { duration_frames: frames, waited_frames: 0.0 };
                self.gains[to] = DeckGain::FadeIn { t: 0.0, step: 1.0 / frames, started: false };
            }
        }
    }

    /// Compute the per-deck gains for this stereo frame and advance active crossfade ramps.
    fn step_gains(&mut self, has: [bool; 2]) -> [f32; 2] {
        // If an incoming deck just delivered its first frame, start both ramps in lockstep.
        for to in 0..2 {
            if has[to]
                && let DeckGain::FadeIn { started: false, step, .. } = self.gains[to]
            {
                let from = 1 - to;
                let step = match self.gains[from] {
                    DeckGain::WaitFadeOut { duration_frames, waited_frames } => {
                        let min_frames = (MIN_XFADE_SECS * SAMPLE_RATE as f32).min(duration_frames);
                        let rem = (duration_frames - waited_frames).max(min_frames);
                        let s = 1.0 / rem;
                        self.gains[from] = DeckGain::FadeOut { t: 0.0, step: s };
                        s
                    }
                    _ => step,
                };
                self.gains[to] = DeckGain::FadeIn { t: 0.0, step, started: true };
            }
        }

        let any_playing = has[0] || has[1];
        let mut out = [0.0f32; 2];
        for i in 0..2 {
            out[i] = match &mut self.gains[i] {
                DeckGain::Full => 1.0,
                DeckGain::Silent => 0.0,
                DeckGain::WaitFadeOut { waited_frames, .. } => {
                    if has[i] {
                        *waited_frames += 1.0;
                    }
                    1.0
                }
                DeckGain::FadeOut { t, step } => {
                    let g = (*t * FRAC_PI_2).cos();
                    if any_playing {
                        *t += *step;
                        if *t >= 1.0 {
                            self.gains[i] = DeckGain::Silent;
                            self.fader.decks[i].fade_done.store(true, Release);
                        }
                    }
                    g
                }
                DeckGain::FadeIn { t, step, started } => {
                    if !*started {
                        0.0
                    } else {
                        let g = (*t * FRAC_PI_2).sin();
                        if has[i] {
                            *t += *step;
                            if *t >= 1.0 {
                                self.gains[i] = DeckGain::Full;
                            }
                        }
                        g
                    }
                }
            };
        }
        out
    }
}

impl Iterator for MixSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.right_ch {
            self.right_ch = false;
            return Some(match self.pending_right.take() {
                Some(r) => {
                    crate::tap::push(r);
                    r
                }
                None => 0.0,
            });
        }
        self.right_ch = true;
        self.apply_cmd();

        let f0 = self.readers[0].pull_frame(&self.fader.decks[0]);
        let f1 = self.readers[1].pull_frame(&self.fader.decks[1]);
        if f0.is_none() && f1.is_none() {
            self.pending_right = None;
            return Some(0.0);
        }

        let [g0, g1] = self.step_gains([f0.is_some(), f1.is_some()]);
        let (l0, r0) = f0.unwrap_or((0.0, 0.0));
        let (l1, r1) = f1.unwrap_or((0.0, 0.0));
        let l = (l0 * g0 + l1 * g1).clamp(-1.0, 1.0) * self.fader.next_gain();
        let r = (r0 * g0 + r1 * g1).clamp(-1.0, 1.0) * self.fader.next_gain();
        crate::tap::push(l);
        self.pending_right = Some(r);
        Some(l)
    }
}

impl rodio::Source for MixSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        NUM_CHANNELS as rodio::ChannelCount
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        SAMPLE_RATE
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

/// Keeps the audio output stream alive for the player's lifetime.
pub struct Audio {
    _stream: rodio::OutputStream,
}

/// One player's sink handle into the shared mixer.
pub struct DeckSink {
    fader: Arc<Fader>,
    deck: usize,
}

/// Open the default output device at 44.1 kHz stereo if it can (else its own rate, which rodio
/// resamples to), and return the live stream plus one sink per deck.
pub fn open(fader: Arc<Fader>) -> Result<(Audio, [DeckSink; 2]), String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let device = cpal::default_host().default_output_device().ok_or("no audio output device")?;
    log::info!("audio device: {}", device.name().unwrap_or_default());
    let default = device.default_output_config().map_err(|e| e.to_string())?;
    let config = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .find(|c| c.channels() == NUM_CHANNELS as cpal::ChannelCount)
        .and_then(|c| c.try_with_sample_rate(cpal::SampleRate(SAMPLE_RATE)).or_else(|| c.try_with_sample_rate(default.sample_rate())))
        .unwrap_or(default);
    let mut stream = match rodio::OutputStreamBuilder::default()
        .with_device(device.clone())
        .with_config(&config.config())
        .with_sample_format(cpal::SampleFormat::F32)
        .open_stream()
    {
        Ok(s) => s,
        Err(e) => {
            log::warn!("can't open the audio output as asked ({e}), using its defaults");
            rodio::OutputStreamBuilder::from_device(device).and_then(|b| b.open_stream_or_fallback()).map_err(|e| e.to_string())?
        }
    };
    stream.log_on_drop(false);
    stream.mixer().add(MixSource::new(fader.clone()));
    let sinks = [DeckSink { fader: fader.clone(), deck: 0 }, DeckSink { fader, deck: 1 }];
    Ok((Audio { _stream: stream }, sinks))
}

/// A sink that discards audio (for demo mode, when no device is needed).
pub fn null(fader: Arc<Fader>) -> [DeckSink; 2] {
    [DeckSink { fader: fader.clone(), deck: 0 }, DeckSink { fader, deck: 1 }]
}

impl Sink for DeckSink {
    fn start(&mut self) -> SinkResult<()> {
        self.fader.decks[self.deck].playing.store(true, Relaxed);
        Ok(())
    }

    fn stop(&mut self) -> SinkResult<()> {
        let d = &self.fader.decks[self.deck];
        // faded out for a pause: stop now and keep what's buffered for the resume. Anything else
        // (the list ending, quitting) plays out what's left, unless flushed.
        if !self.fader.silent() && d.playing.load(Relaxed) {
            while !d.is_drained() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        d.playing.store(false, Relaxed);
        Ok(())
    }

    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let samples = packet.samples().map_err(|e| SinkError::OnWrite(e.to_string()))?;
        let d = &self.fader.decks[self.deck];
        d.push(converter.f64_to_f32(samples));
        // keep about half a second queued (packets run about 1600 samples)
        while d.queue_len.load(Relaxed) > 26 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples_for(ms: u32) -> usize {
        (ms * SAMPLE_RATE / 1000 * NUM_CHANNELS as u32) as usize
    }

    fn play_on(src: &mut MixSource, deck: usize, ms: u32, val: f32) -> Vec<f32> {
        let n = samples_for(ms);
        src.fader.decks[deck].playing.store(true, Relaxed);
        src.fader.decks[deck].push(vec![val; n]);
        (0..n).map(|_| src.next().unwrap()).collect()
    }

    #[test]
    fn fades_take_as_long_as_they_say() {
        let f = Fader::new();
        let mut src = MixSource::new(f.clone());
        f.fade(false, OUT_MS);
        let out = play_on(&mut src, 0, OUT_MS + 20, 1.0);
        let per_ms = samples_for(1);
        let silent_from = out.iter().position(|&g| g == 0.0).unwrap();
        assert!(silent_from.abs_diff(OUT_MS as usize * per_ms) <= per_ms, "{silent_from}");
        assert!(out.windows(2).all(|w| w[1] <= w[0]));
        f.fade(true, IN_MS);
        let out = play_on(&mut src, 0, IN_MS + 20, 1.0);
        let full_from = out.iter().position(|&g| g == 1.0).unwrap();
        assert!(full_from.abs_diff(IN_MS as usize * per_ms) <= per_ms, "{full_from}");
    }

    #[test]
    fn a_new_track_drops_a_paused_tail() {
        let f = Fader::new();
        let mut src = MixSource::new(f.clone());
        f.decks[0].push(vec![1.0; samples_for(10)]);
        f.decks[0].playing.store(false, Relaxed);
        f.reset(0);
        f.decks[0].playing.store(true, Relaxed);
        let out: Vec<f32> = (0..samples_for(10)).map(|_| src.next().unwrap()).collect();
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn crossfade_waits_for_incoming_then_blends_equal_power() {
        let f = Fader::new();
        let mut src = MixSource::new(f.clone());
        let ms = 100;
        let frames = (ms * SAMPLE_RATE / 1000) as usize;
        // Deck 0 plays L=1.0, R=0.0; Deck 1 plays L=0.0, R=1.0 so we can read both gains cleanly
        let mk = |l: f32, r: f32, n_frames: usize| -> Vec<f32> {
            (0..n_frames).flat_map(|_| [l, r]).collect()
        };

        f.decks[0].playing.store(true, Relaxed);
        f.decks[0].push(mk(1.0, 0.0, frames * 2));
        f.start_crossfade(0, 1, ms);

        // Before Deck 1 has any packets, Deck 0 stays at full volume (WaitFadeOut)
        for _ in 0..100 {
            let l = src.next().unwrap();
            let r = src.next().unwrap();
            assert!((l - 1.0).abs() < 1e-5 && r == 0.0, "expected full deck 0 while waiting: ({l}, {r})");
        }
        assert!(!f.is_fade_done(0));

        // Now Deck 1 starts playing: equal-power crossfade begins on this frame
        f.decks[1].playing.store(true, Relaxed);
        f.decks[1].push(mk(0.0, 1.0, frames + 200));
        let mut pairs = Vec::with_capacity(frames + 50);
        for _ in 0..frames + 50 {
            pairs.push((src.next().unwrap(), src.next().unwrap()));
        }

        // First frame: deck 0 near 1.0, deck 1 near 0.0
        assert!(pairs[0].0 > 0.99 && pairs[0].1 < 0.01, "{:?}", pairs[0]);
        // Equal power throughout the ramp: g0^2 + g1^2 == 1.0
        for &(g0, g1) in &pairs[..frames] {
            let power = g0 * g0 + g1 * g1;
            assert!((power - 1.0).abs() < 0.02, "power {power} at ({g0}, {g1})");
        }
        // Monotonic fade-out and fade-in
        assert!(pairs.windows(2).all(|w| w[1].0 <= w[0].0 + 1e-5 && w[1].1 >= w[0].1 - 1e-5));
        // After the ramp: deck 0 silent, deck 1 full, fade_done set
        let last = *pairs.last().unwrap();
        assert!(last.0 == 0.0 && (last.1 - 1.0).abs() < 1e-5, "{last:?}");
        assert!(f.is_fade_done(0));
    }

    #[test]
    fn pausing_mid_crossfade_holds_ramp_until_resumed() {
        let f = Fader::new();
        let mut src = MixSource::new(f.clone());
        let ms = 100;
        let frames = (ms * SAMPLE_RATE / 1000) as usize;
        let mk = |l: f32, r: f32, n: usize| -> Vec<f32> { (0..n).flat_map(|_| [l, r]).collect() };

        f.decks[0].playing.store(true, Relaxed);
        f.decks[1].playing.store(true, Relaxed);
        f.decks[0].push(mk(1.0, 0.0, frames * 2));
        f.decks[1].push(mk(0.0, 1.0, frames * 2));
        f.start_crossfade(0, 1, ms);

        // Run halfway through the crossfade
        let mut mid = (0.0, 0.0);
        for _ in 0..frames / 2 {
            mid = (src.next().unwrap(), src.next().unwrap());
        }
        assert!(mid.0 > 0.5 && mid.1 > 0.5, "{mid:?}");

        // Pause both decks
        f.decks[0].playing.store(false, Relaxed);
        f.decks[1].playing.store(false, Relaxed);
        for _ in 0..200 {
            assert_eq!(src.next().unwrap(), 0.0);
        }
        assert!(!f.is_fade_done(0));

        // Resume: continues smoothly from mid
        f.decks[0].playing.store(true, Relaxed);
        f.decks[1].playing.store(true, Relaxed);
        let resumed = (src.next().unwrap(), src.next().unwrap());
        assert!((resumed.0 - mid.0).abs() < 0.01 && (resumed.1 - mid.1).abs() < 0.01, "mid={mid:?} resumed={resumed:?}");
    }

    #[test]
    fn aborting_crossfade_mutes_outgoing_and_restores_incoming() {
        let f = Fader::new();
        let mut src = MixSource::new(f.clone());
        let mk = |l: f32, r: f32, n: usize| -> Vec<f32> { (0..n).flat_map(|_| [l, r]).collect() };
        f.decks[0].playing.store(true, Relaxed);
        f.decks[1].playing.store(true, Relaxed);
        f.decks[0].push(mk(1.0, 0.0, 10_000));
        f.decks[1].push(mk(0.0, 1.0, 10_000));
        f.start_crossfade(0, 1, 500);
        let _ = (src.next(), src.next());

        f.flush(0);
        f.set_solo(1);
        let (l, r) = (src.next().unwrap(), src.next().unwrap());
        assert_eq!(l, 0.0);
        assert!((r - 1.0).abs() < 1e-5);
    }
}
