// The audio output: librespot's rodio sink, redone so pausing and resuming fade as the samples
// are played. librespot's mixer scales samples when they're decoded, about half a second before
// they're heard, so a fade there came late, and pausing waited for the faded buffer to drain.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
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

/// What the app and the audio thread share: where the fade is and where it's going.
pub struct Fader {
    level: AtomicU32,   // f32 bits, 0..1 along the fade; the gain is its square
    target: AtomicU32,  // f32 bits, 0 or 1
    step: AtomicU32,    // f32 bits, how far `level` moves per sample
    flushed: AtomicU64, // bumps drop what's buffered
    stopped: AtomicBool,
}

impl Fader {
    pub fn new() -> Arc<Fader> {
        Arc::new(Fader {
            level: AtomicU32::new(1f32.to_bits()),
            target: AtomicU32::new(1f32.to_bits()),
            step: AtomicU32::new(1f32.to_bits()),
            flushed: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        })
    }

    /// Fade to silence (`up` false) or full over `ms`, from wherever it is now.
    pub fn fade(&self, up: bool, ms: u32) {
        let samples = (ms as f32 * SAMPLE_RATE as f32 / 1000.0 * NUM_CHANNELS as f32).max(1.0);
        self.step.store((1.0 / samples).to_bits(), Relaxed);
        self.target.store(if up { 1f32 } else { 0f32 }.to_bits(), Relaxed);
    }

    /// A new track: full volume at once, and if the output is paused, drop the old track's
    /// buffered tail so it isn't heard when the new one starts.
    pub fn reset(&self) {
        self.target.store(1f32.to_bits(), Relaxed);
        self.level.store(1f32.to_bits(), Relaxed);
        if self.stopped.load(Relaxed) {
            self.flushed.fetch_add(1, Relaxed);
        }
    }

    fn silent(&self) -> bool {
        f32::from_bits(self.target.load(Relaxed)) == 0.0
    }

    /// The next sample's gain, moving the fade along (run on the audio thread).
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

/// One decoded packet on its way out, faded as it plays.
struct Packet {
    samples: Vec<f32>,
    at: usize,
    fader: Arc<Fader>,
    flushed: u64,
}

impl Iterator for Packet {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.fader.flushed.load(Relaxed) != self.flushed {
            return None;
        }
        let s = *self.samples.get(self.at)?;
        self.at += 1;
        let heard = s * self.fader.next_gain();
        crate::tap::push(heard);
        Some(heard)
    }
}

impl rodio::Source for Packet {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.samples.len() - self.at)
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

pub struct FadeSink {
    sink: rodio::Sink,
    _stream: rodio::OutputStream,
    fader: Arc<Fader>,
}

/// The default output device, at 44.1 kHz stereo if it can (else its own rate, which rodio
/// resamples to), as librespot's rodio backend does.
pub fn open(fader: Arc<Fader>) -> Result<FadeSink, String> {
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
    let sink = rodio::Sink::connect_new(stream.mixer());
    Ok(FadeSink { sink, _stream: stream, fader })
}

impl Sink for FadeSink {
    fn start(&mut self) -> SinkResult<()> {
        self.fader.stopped.store(false, Relaxed);
        self.sink.play();
        Ok(())
    }

    fn stop(&mut self) -> SinkResult<()> {
        // faded out for a pause: stop now and keep what's buffered for the resume. Anything else
        // (the list ending, quitting) plays out what's left, as librespot does.
        if !self.fader.silent() {
            self.sink.sleep_until_end();
        }
        self.sink.pause();
        self.fader.stopped.store(true, Relaxed);
        Ok(())
    }

    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let samples = packet.samples().map_err(|e| SinkError::OnWrite(e.to_string()))?;
        self.sink.append(Packet {
            samples: converter.f64_to_f32(samples),
            at: 0,
            fader: self.fader.clone(),
            flushed: self.fader.flushed.load(Relaxed),
        });
        // keep about half a second queued (packets run about 1600 samples)
        while self.sink.len() > 26 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(fader: &Arc<Fader>, ms: u32) -> Vec<f32> {
        let n = (ms * SAMPLE_RATE / 1000 * NUM_CHANNELS as u32) as usize;
        Packet { samples: vec![1.0; n], at: 0, fader: fader.clone(), flushed: 0 }.collect()
    }

    #[test]
    fn fades_take_as_long_as_they_say() {
        let f = Fader::new();
        f.fade(false, OUT_MS);
        let out = play(&f, OUT_MS + 20);
        let per_ms = (SAMPLE_RATE / 1000 * NUM_CHANNELS as u32) as usize;
        let silent_from = out.iter().position(|&g| g == 0.0).unwrap();
        assert!(silent_from.abs_diff(OUT_MS as usize * per_ms) <= per_ms, "{silent_from}");
        assert!(out.windows(2).all(|w| w[1] <= w[0]));
        f.fade(true, IN_MS);
        let out = play(&f, IN_MS + 20);
        let full_from = out.iter().position(|&g| g == 1.0).unwrap();
        assert!(full_from.abs_diff(IN_MS as usize * per_ms) <= per_ms, "{full_from}");
    }

    #[test]
    fn a_new_track_drops_a_paused_tail() {
        let f = Fader::new();
        f.stopped.store(true, Relaxed);
        f.reset();
        assert_eq!(play(&f, 10).len(), 0);
    }
}
