// Debug builds only: `SPOT_DEMO=1 spot --headless` is a player with no login, network or sound.
// It pretends to play what's in its cache, with a made-up tune for the visuals to move to, so
// the TUI can be worked on (and screenshotted) without stopping real music. Give it a cache of
// its own with XDG_CACHE_HOME; `dev/demo.sh` does all of that.

use crate::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static PLAYING: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| cfg!(debug_assertions) && std::env::var_os("SPOT_DEMO").is_some())
}

/// Each turn of the main loop: what's wanted is what happens.
pub fn tick(app: &mut App) {
    if app.cur.is_none() {
        return;
    }
    if app.want_play != app.playing || !app.loaded && app.want_play {
        app.pos_ms = app.position();
        app.playing = app.want_play;
        app.loaded = true;
        app.pos_at = app.playing.then(Instant::now);
        if app.playing {
            app.record_history();
        }
    }
    PLAYING.store(app.playing, Relaxed);
    if app.playing && app.now().is_some_and(|t| t.ms > 0 && app.position() >= t.ms) {
        app.skip_soon(1);
    }
}

/// A tune at 118 bpm, into the tap in real time: kick, bass, hats, chords and a melody, coming
/// and going through a verse and a chorus.
pub fn band() {
    std::thread::spawn(|| {
        const RATE: f32 = 44100.0;
        let start = Instant::now();
        let mut n = 0u64;
        let mut noise = 1u32;
        loop {
            std::thread::sleep(Duration::from_millis(5));
            let due = (start.elapsed().as_secs_f32() * RATE) as u64;
            if !PLAYING.load(Relaxed) {
                n = due;
                continue;
            }
            while n < due {
                let t = n as f32 / RATE;
                n += 1;
                let beat = t * 118.0 / 60.0;
                let (b, bar) = (beat.fract(), (beat / 4.0) as usize);
                let big = (bar / 4) % 2 == 1;
                let tau = std::f32::consts::TAU;
                let secs = b * 60.0 / 118.0;
                let kick = (tau * (48.0 * secs + 9.0 * (1.0 - (-secs * 30.0).exp()))).sin() * (-secs * 9.0).exp();
                let root = [55.0, 43.65, 65.4, 49.0][bar % 4];
                let bass = (tau * root * t).sin() * 0.5 * (0.4 + 0.6 * b);
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let eighth = (beat * 2.0).fract();
                let hat = (noise as f32 / u32::MAX as f32 - 0.5) * (-eighth * 9.0).exp() * if big { 0.5 } else { 0.2 };
                let chord: f32 = [4.0, 5.0, 6.0, 8.0].iter().map(|k| (tau * root * k * t).sin()).sum::<f32>() * if big { 0.1 } else { 0.04 };
                let step = [8.0, 10.0, 12.0, 15.0, 16.0, 12.0, 10.0, 9.0][(beat * 2.0) as usize % 8];
                let lead = (tau * root * step * t).sin() * (-eighth * 3.0).exp() * 0.22;
                let pan = (t * 0.7).sin() * 0.5;
                let mono = kick * 0.8 + bass * 0.5 + hat * 0.4;
                tap::push((mono + chord + lead * (1.0 - pan)) * 0.45);
                tap::push((mono + chord * 0.6 + lead * (1.0 + pan)) * 0.45);
            }
        }
    });
}

/// Words for the demo's songs, made up.
pub fn words() -> lyrics::Lyrics {
    const LINES: [&str; 10] = [
        "The needle finds the edge of the night", "Every window holds a little light", "♪", "Turn it up until the streetlamps sway",
        "We were never going home anyway", "Oh, let the colors run", "Carry me on", "Paint the ceiling with the morning sun", "Louder than the dawn and longer than the longest way home, every single one of us singing all the wrong words together again", "♪",
    ];
    let lines = (0..80).map(|i| lyrics::LyricLine { ms: 1500 + i * 3400, words: LINES[i as usize % LINES.len()].into() }).collect();
    lyrics::Lyrics { synced: true, lines }
}
