// What the interface is lit by: the playing song's cover (its colors, crossfading from song to
// song) and its sound. Kept only while a terminal is attached.

use crate::{canvas::{Blocks, Rgb, rgb}, chroma, scenes::{Cover, Palette}, shape::Shape, stage::Stage, tap::{Ear, Sound}, *};

/// How long the colors take to turn from one song's to the next.
const TURN: f32 = 0.9;
/// Before any cover: warm amber and friends.
const PLAIN: [Rgb; 5] = [[0.93, 0.64, 0.36], [0.85, 0.45, 0.45], [0.60, 0.55, 0.85], [0.40, 0.70, 0.70], [0.90, 0.80, 0.55]];

pub struct Light {
    pub ear: Option<Ear>,
    pub sound: Sound,
    from: [Rgb; 5],
    to: [Rgb; 5],
    turned: Instant,
    url: Option<String>, // the cover wanted
    pub cover: Option<Arc<Cover>>,
    pub blocks: Blocks,
    pub focused: bool, // the terminal has the keyboard, as far as it says
    pub last: Instant, // the last frame, and the time since the one before
    pub dt: f32,
    pub cost: Duration, // what drawing a frame takes, so slow terminals get fewer
    still_since: Option<Instant>,
    pub shape: Option<Shape>,
    pub stage: Option<Stage>,
    pub glow: glow::Glow,
    pub scrub: Option<u64>, // where a drag along the waveform has got to (ms); it seeks there when let go
    pub words: bool, // lyrics on show (`w`)
    pub lyrics: Option<(String, Option<Arc<lyrics::Lyrics>>)>, // for which song; None in it: has none, or on their way
}

impl Default for Light {
    fn default() -> Self {
        let now = Instant::now();
        Light {
            ear: None, sound: Sound::default(), from: PLAIN, to: PLAIN, turned: now, url: None, cover: None, blocks: Blocks::Halves,
            focused: true, last: now, dt: 0.0, cost: Duration::ZERO, still_since: None, shape: None, stage: None, glow: Default::default(), scrub: None, words: true, lyrics: None,
        }
    }
}

/// The terminal's background, or a likely one if it didn't say.
pub fn ground() -> Rgb {
    let light = LIGHT.load(std::sync::atomic::Ordering::Relaxed);
    rgb(bg_hex().unwrap_or(if light { 0xffffff } else { 0x141414 }))
}

impl Light {
    pub fn turning(&self) -> bool {
        self.turn() < 1.0
    }

    fn turn(&self) -> f32 {
        let t = (self.turned.elapsed().as_secs_f32() / TURN).min(1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The colors now.
    pub fn palette(&self) -> Palette {
        let light = LIGHT.load(std::sync::atomic::Ordering::Relaxed);
        let to = chroma::palette(&self.to, ground(), light);
        match self.turn() {
            1.0 => to,
            t => chroma::between(&chroma::palette(&self.from, ground(), light), &to, t),
        }
    }

    /// Something's still moving: the sound, or what follows it, or the colors.
    fn stirring(&self) -> bool {
        self.turn() < 1.0 || self.still_since.is_none_or(|t| t.elapsed() < Duration::from_secs(if self.stage.is_some() { 3 } else { 1 }))
    }
}

impl App {
    /// Before each frame: listen, note the song's shape, and follow the song to its cover.
    pub fn light_up(&mut self) {
        let l = &mut self.light;
        l.dt = l.last.elapsed().as_secs_f32().min(0.25);
        l.last = Instant::now();
        if let Some(ear) = &mut l.ear {
            l.sound = ear.listen().clone();
        }
        if self.playing || l.sound.level > 0.0 {
            l.still_since = None;
        } else {
            l.still_since.get_or_insert_with(Instant::now);
        }
        let now = self.now().map(|t| (t.uri.clone(), t.cover.clone(), t.ms));
        let at = now.as_ref().map_or(0.0, |n| self.position() as f32 / n.2.max(1) as f32);
        let l = &mut self.light;
        let uri = now.as_ref().map(|n| n.0.as_str());
        if l.shape.as_ref().map(|s| s.uri.as_str()) != uri {
            if let Some(s) = &mut l.shape {
                s.save();
            }
            l.shape = uri.map(Shape::load);
        }
        if self.playing && self.want_play
            && let Some(s) = &mut l.shape
        {
            s.note(at, l.sound.rms);
        }
        // not for songs being skipped past
        if let Some(u) = uri.filter(|_| self.load_at.is_none()).filter(|u| l.lyrics.as_ref().is_none_or(|w| w.0 != *u)) {
            l.lyrics = Some((u.to_string(), None));
            if demo::on() {
                l.lyrics = Some((u.to_string(), Some(Arc::new(lyrics::kept(u).unwrap_or_else(demo::words)))));
            } else if is_song(u) {
                let (sess, tx, uri) = (self.sess.subscribe(), self.tx.clone(), u.to_string());
                self.rt.spawn(async move {
                    match lyrics::fetch(sess, &uri).await {
                        Ok(Some(w)) => _ = tx.send(Msg::Lyrics(uri, Arc::new(w))),
                        Ok(None) => {}
                        Err(e) => log::debug!("lyrics of {uri}: {e}"),
                    }
                });
            }
        }
        let url = now.and_then(|n| n.1);
        if url != l.url {
            l.url = url.clone();
            if let Some(url) = url {
                let tx = self.tx.clone();
                self.rt.spawn(async move {
                    if let Some(c) = art::pixels(&url).await {
                        let raw = chroma::extract(&c.px);
                        let _ = tx.send(Msg::Cover(url, Arc::new(c), raw));
                    }
                });
            }
        }
    }

    pub fn on_cover(&mut self, url: String, cover: Arc<Cover>, raw: [Rgb; 5]) {
        let l = &mut self.light;
        if l.url.as_ref() != Some(&url) {
            return;
        }
        let t = l.turn();
        l.from = std::array::from_fn(|i| canvas::blend(l.from[i], l.to[i], t));
        l.to = raw;
        l.turned = Instant::now();
        l.cover = Some(cover);
    }

    pub fn on_lyrics(&mut self, uri: String, w: Arc<lyrics::Lyrics>) {
        if let Some(l) = self.light.lyrics.as_mut().filter(|l| l.0 == uri) {
            l.1 = Some(w);
        }
    }

    /// Where the playhead's drawn: where it's being dragged to, else where the song is.
    pub fn playhead(&self) -> u64 {
        self.light.scrub.unwrap_or_else(|| self.position())
    }

    /// When the next frame of motion is due, if anything on screen moves: at the `fps` asked for
    /// while the terminal has the keyboard (or the Stage is up, which is there to be watched),
    /// slower if drawing takes long. In the background, only the clock ticks.
    pub fn next_frame(&self) -> Option<Instant> {
        let l = &self.light;
        let fps = self.settings.fps;
        if self.terminal.is_none() || fps == 0 || !(l.focused || l.stage.is_some()) || !l.stirring() {
            return None;
        }
        let every = Duration::from_secs_f32(1.0 / fps as f32).max(l.cost * 3);
        Some(l.last + every)
    }
}
