// The Stage (`z`): the song over the whole screen. A scene moved by its sound, its words in the
// middle as they're sung, and its name, which steps aside once it's been read.

use crate::{canvas::{Canvas, blend}, deck::{over, short_title, waveform}, lettering::Weight, scenes::{Moment, Scene}, *};
use ratatui::layout::Rect;

/// How long the song's name (and the keys) stay after a key, or a new song.
const LINGER: Duration = Duration::from_secs(7);

pub struct Stage {
    scenes: Vec<Box<dyn Scene>>,
    at: usize,
    canvas: Option<Canvas>,
    t: f32,
    song: String,
    pub touched: Instant,
    line: (usize, Instant), // the words' line on show, and since when
}

fn remembered() -> usize {
    fs::read_to_string(cache_dir().join("scene")).ok().and_then(|s| {
        let all = scenes::all();
        all.iter().position(|sc| sc.name() == s.trim())
    }).unwrap_or(0)
}

impl Stage {
    pub fn new() -> Stage {
        Stage { scenes: scenes::all(), at: remembered(), canvas: None, t: 0.0, song: String::new(), touched: Instant::now(), line: (usize::MAX, Instant::now()) }
    }

    fn pick(&mut self, i: usize) -> Option<&'static str> {
        (i < self.scenes.len()).then(|| {
            self.at = i;
            self.canvas = None;
            self.t = 0.0;
            let name = self.scenes[i].name();
            let _ = fs::write(cache_dir().join("scene"), name);
            name
        })
    }
}

impl App {
    /// `z`: the Stage, or back from it.
    pub fn toggle_stage(&mut self) {
        self.light.stage = if self.light.stage.is_some() { None } else { Some(Stage::new()) };
        self.art.again();
    }

    /// `w`: the words, here and on the deck.
    pub fn toggle_words(&mut self) {
        self.light.words = !self.light.words;
        let some = self.light.lyrics.as_ref().is_some_and(|l| l.1.is_some());
        self.flash(match (self.light.words, some) {
            (true, true) => "words on",
            (true, false) => "words on (this song has none)",
            (false, _) => "words off",
        });
    }

    /// The Stage's own keys; false for one that means what it does everywhere.
    pub fn on_stage_key(&mut self, k: Key) -> bool {
        let Some(s) = &mut self.light.stage else { return false };
        s.touched = Instant::now();
        let n = s.scenes.len();
        let to = match k {
            Key::Esc | Key::Backspace | Key::Char('z') => {
                self.toggle_stage();
                return true;
            }
            Key::Right | Key::Down | Key::Tab | Key::Char('v' | 'l' | 'j') => (s.at + 1) % n,
            Key::Left | Key::Up | Key::BackTab | Key::Char('h' | 'k') => (s.at + n - 1) % n,
            Key::Char(c @ '1'..='9') => c as usize - '1' as usize,
            Key::Char(' ' | 'n' | 'p' | ',' | '.' | '+' | '=' | '-' | 's' | 'r' | 'L' | 't' | 'y' | 'w' | '?' | 'q' | 'd') => return false,
            // anything else is about the lists: they're where it happens
            Key::Char('/' | 'a' | 'A' | 'R' | 'o' | 'Q' | 'm') => {
                self.toggle_stage();
                return false;
            }
            _ => return true,
        };
        if let Some(name) = s.pick(to) {
            self.flash(name);
        }
        true
    }
}

pub fn draw_stage(f: &mut Frame, app: &mut App, area: Rect, th: &Theme) {
    let Some(mut s) = app.light.stage.take() else { return };
    let p = lights(&app.light, th);
    let now = app.now().cloned();
    let (pos, len) = now.as_ref().map_or((0, 1), |t| (app.playhead().min(t.ms), t.ms.max(1)));
    let at = pos as f32 / len as f32;
    let uri = now.as_ref().map(|t| t.uri.as_str()).unwrap_or_default();
    if s.song != uri {
        s.song = uri.into();
        s.touched = Instant::now();
    }
    let fits = s.canvas.as_ref().is_some_and(|c| (c.w, c.h) == (area.width as usize * 2, area.height as usize * 4));
    let mut canvas = s.canvas.take().filter(|_| fits).unwrap_or_else(|| Canvas::new(area.width, area.height, p.ground));
    canvas.ground = p.ground;
    s.t += app.light.dt;
    let cover = app.light.cover.clone();
    let m = Moment { sound: &app.light.sound, palette: &p, cover: cover.as_deref(), t: s.t, dt: app.light.dt, progress: at, playing: app.playing };
    s.scenes[s.at].draw(&mut canvas, &m);

    // over a copy: the scene gets its own pixels back next frame, without the words on them
    let mut c = Canvas::new(area.width, area.height, p.ground);
    c.copy(&canvas);
    let (w, h) = (c.w, c.h);

    // the words: this line large, the next small under it
    if let Some(words) = app.light.lyrics.as_ref().filter(|_| app.light.words).and_then(|l| l.1.clone()).filter(|w| w.synced)
        && let Some(i) = words.at(pos + 150)
    {
        if s.line.0 != i {
            s.line = (i, Instant::now());
        }
        let text = words.lines[i].words.trim();
        if !text.is_empty() && text != "♪" {
            let since = s.line.1.elapsed().as_secs_f32();
            let ease = 1.0 - (1.0 - (since / 0.25).min(1.0)).powi(3);
            // larger in half blocks, which have half the detail each way
            let size = if app.light.blocks == canvas::Blocks::Octants { (h as f32 / 14.0).clamp(9.0, 20.0) } else { (h as f32 / 9.0).clamp(14.0, 28.0) };
            let lines = whole(text, size, w * 82 / 100);
            let total: usize = lines.iter().map(|m| m.h + 2).sum();
            let mut y = (h * 42 / 100) as i32 - total as i32 / 2 + ((1.0 - ease) * 5.0) as i32;
            for m in &lines {
                let x = (w - m.w.min(w)) as i32 / 2;
                halo(&mut c, m, x, y, ease * 0.85);
                c.ink(m, x, y, ease, |_, _| p.ink);
                y += m.h as i32 + 2;
            }
        }
    }

    // the song's name and how far in it is, for a while; then only a thread of light at the foot
    let idle = s.touched.elapsed();
    let show = 1.0 - ((idle.as_secs_f32() - LINGER.as_secs_f32()) / 0.8).clamp(0.0, 1.0);
    let pad = 3usize;
    let card_rows = 10.min(area.height as usize / 3);
    let top = h - card_rows * 4;
    let mut title = None;
    let cover_rows = card_rows.saturating_sub(3) as u16;
    let cover_w = app.art.columns(cover_rows) as usize;
    let tx = pad + cover_w + 3;
    if show > 0.0 {
        c.shade(top.saturating_sub(16), h, p.ground, 0.82 * show);
        if let Some(t) = &now {
            let room = (w).saturating_sub((tx + pad) * 2);
            let fine = app.light.blocks == canvas::Blocks::Octants;
            title = fine.then(|| lettering::fitted(short_title(&t.name), Weight::Black, room, (cover_rows as usize).saturating_sub(3) * 4)).flatten();
            if let Some(m) = &title {
                c.ink(m, (tx * 2) as i32, top as i32 + 1, show, |_, _| p.ink);
            }
        }
        waveform(&mut c, app, &p, (pad * 2, h - 12, w - pad * 4, 8), at);
    } else {
        let to = (w as f32 * at) as i32;
        (0..to).for_each(|x| c.over(x, h as i32 - 1, blend(p.lights[0], p.lights[1], x as f32 / w as f32), 0.8));
    }
    c.render(f.buffer_mut(), area, app.light.blocks);
    app.hits.push((area, Hot::Toggle));
    if show > 0.0 {
        let y = area.bottom() - 3;
        app.hits.push((Rect { x: area.x + pad as u16, y, width: area.width - 2 * pad as u16, height: 2 }, Hot::Seek(area.x + pad as u16, area.width - 2 * pad as u16)));
    }

    if let Some(t) = now.as_ref().filter(|_| show >= 1.0) {
        let y = area.y + (top / 4) as u16;
        if !app.art.draw(f, t.cover.as_deref(), area.x + pad as u16, y, cover_rows) {
            wall::blank_cover(f, app, Rect { x: area.x + pad as u16, y, width: cover_w as u16, height: cover_rows }, &t.name, false, th);
        }
        let row = |dy: u16| Rect { x: area.x + tx as u16, y: y + dy, width: area.width.saturating_sub(tx as u16 + pad as u16), height: 1 };
        let last = cover_rows.saturating_sub(1);
        if title.is_none() {
            over(f, Line::from(Span::styled(fit(&t.name, row(0).width as usize), Style::new().fg(th.text).bold())), row(0));
        }
        over(f, Line::from(vec![Span::styled(t.artists.clone(), Style::new().fg(th.accent).bold()), Span::styled(format!("   {}", t.album), Style::new().fg(th.sub)), Span::styled(if app.liked.contains(&t.uri) { "  ♥" } else { "" }, Style::new().fg(th.pink))]), row(last.saturating_sub(1)));
        over(f, Line::from(vec![Span::styled(format!("{} / {}", mmss(pos), mmss(t.ms)), Style::new().fg(th.sub))]), row(last));
    }
    s.canvas = Some(canvas);
    app.light.stage = Some(s);
    if show >= 1.0 || app.note.is_some() || !app.status.is_empty() {
        draw_status(f, app, Rect { y: area.bottom() - 1, height: 1, ..area }, th);
    }
}

/// All of `text`, in capitals `size` tall or as much smaller as it takes to be three lines at
/// most: a long line shrinks, and is never cut.
fn whole(text: &str, size: f32, w: usize) -> Vec<Arc<canvas::Mask>> {
    let mut size = size.round();
    loop {
        // as many lines as it likes: it's the size that gives
        let lines = lettering::block(text, lettering::Face { size, weight: Weight::Black }, w, 12);
        // a line or two at the full size; three only once it's smaller
        if lines.len() <= 2 || size <= 8.0 || size <= 11.0 && lines.len() <= 3 {
            return lines;
        }
        size -= 1.0;
    }
}

/// The scene dimmed around letters, in their own shape and softly, so they read over anything
/// without a box behind them.
fn halo(c: &mut Canvas, m: &canvas::Mask, x: i32, y: i32, a: f32) {
    const R: usize = 5;
    let (w, h) = (m.w + 4 * R, m.h + 4 * R);
    let mut k = vec![0f32; w * h];
    for my in 0..m.h {
        k[(my + 2 * R) * w + 2 * R..][..m.w].copy_from_slice(&m.ink[my * m.w..][..m.w]);
    }
    // blurred by a running mean, along then down
    let blur = |src: &[f32], n: usize, len: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0f32; src.len()];
        for line in 0..n {
            let mut sum = 0.0;
            for i in 0..len + R {
                if i < len {
                    sum += src[at(line, i)];
                }
                if i > 2 * R {
                    sum -= src[at(line, i - 2 * R - 1)];
                }
                if i >= R {
                    out[at(line, i - R)] = sum / (2 * R + 1) as f32;
                }
            }
        }
        out
    };
    let k = blur(&k, h, w, &|line, i| line * w + i);
    let k = blur(&k, w, h, &|line, i| i * w + line);
    let ground = c.ground;
    for (i, v) in k.iter().enumerate().filter(|(_, v)| **v > 0.005) {
        c.over(x + (i % w) as i32 - 2 * R as i32, y + (i / w) as i32 - 2 * R as i32, ground, a * (v * 3.0).min(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_shrink_and_are_never_cut() {
        let text = "a fairly long line of words that goes on for rather longer than most of them do, and then on";
        let (short, long) = (whole("a short one", 16.0, 230), whole(text, 16.0, 230));
        assert_eq!(short.len(), 1);
        assert!(long.len() <= 3 && long[0].h < short[0].h, "{} lines", long.len());
        // nothing's missing: given endless room at that size, the ink is the same but for the breaks
        assert!(long.iter().all(|m| m.w <= 230));
        let ink = |l: &[Arc<canvas::Mask>]| l.iter().flat_map(|m| &m.ink).sum::<f32>();
        let all = (8..=16).map(|s| ink(&lettering::block(text, lettering::Face { size: s as f32, weight: Weight::Black }, 9999, 1)));
        assert!(all.into_iter().any(|a| (a - ink(&long)).abs() / a < 0.04));
    }

    #[test]
    fn the_halo_is_centered_on_the_letters_and_fades_out() {
        let mut c = Canvas::new(30, 12, [0.0; 3]);
        c.fill(|_, _| [1.0; 3]);
        halo(&mut c, &canvas::Mask { w: 10, h: 10, ink: vec![1.0; 100] }, 25, 19, 1.0);
        assert!(c.get(30, 24)[0] < 0.05);
        assert!((c.get(22, 24)[0] - c.get(37, 24)[0]).abs() < 0.01);
        assert!((c.get(30, 16)[0] - c.get(30, 31)[0]).abs() < 0.01);
        assert_eq!(c.get(5, 24)[0], 1.0);
    }
}
