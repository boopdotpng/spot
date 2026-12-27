// The deck, along the top: what's playing, its cover lighting everything around it, its name in
// large type, and its own waveform to seek on.

use crate::{canvas::{Canvas, Rgb, blend}, lettering::Weight, *};
use ratatui::layout::Rect;

/// The playing mark: three little bars that move with the bass, the middle and the treble.
/// Paused, a pause sign.
pub fn dancer(app: &App) -> String {
    if !app.playing {
        return "‖".into();
    }
    if app.settings.fps == 0 {
        return "▶".into();
    }
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let s = &app.light.sound;
    BARS[((s.bass * 0.7 + s.beat * 0.4) * 7.9).min(7.0) as usize].to_string()
}

/// A song's name without what its credits already say, for the large type: "Song (feat. X)" and
/// "Song - 2011 Remaster" are "Song".
pub fn short_title(s: &str) -> &str {
    let lower = s.to_lowercase();
    // the same length lowercased, or the places found wouldn't be the original's
    if lower.len() != s.len() {
        return s;
    }
    let extras = [" (feat", " (ft", " (with ", " [feat", " [with ", " feat. "];
    let mut end = extras.iter().filter_map(|e| lower.find(e)).min().unwrap_or(s.len());
    if let Some(i) = lower.find(" - ").filter(|&i| lower[i..].contains("remaster") || lower[i..].contains("version") || lower[i..].contains("edit")) {
        end = end.min(i);
    }
    match s.get(..end).map(str::trim) {
        Some(t) if !t.is_empty() => t,
        _ => s,
    }
}

/// Text over what's drawn already, keeping the background it's on.
pub fn over(f: &mut Frame, line: Line, area: Rect) {
    let mut x = area.x;
    let buf = f.buffer_mut();
    for span in line.spans {
        if x >= area.right() || area.height == 0 {
            break;
        }
        let (at, _) = buf.set_stringn(x, area.y, span.content.as_ref(), (area.right() - x) as usize, Style::new());
        for cx in x..at {
            let cell = &mut buf[(cx, area.y)];
            let bg = cell.bg;
            cell.set_style(span.style);
            if span.style.bg.is_none() {
                cell.bg = bg;
            }
        }
        x = at;
    }
}

pub fn width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.width()).sum()
}

/// The song's shape from `x`, `y` on the canvas, `w` by `h` pixels: a bar a cell, what's played
/// lit, what's ahead dim, and the playhead moving with the sound. Parts not heard yet are a line.
pub fn waveform(c: &mut Canvas, app: &App, p: &scenes::Palette, (x, y, w, h): (usize, usize, usize, usize), at: f32) {
    let s = &app.light.sound;
    let ground = c.ground;
    let bars = w / 2;
    let head = (at * bars as f32) as usize;
    for b in 0..bars {
        let u = (b as f32 + 0.5) / bars as f32;
        let mut tall = app.light.shape.as_ref().and_then(|s| s.at(u)).map_or(0.0, |v| v * h as f32).max(1.0);
        let mut color: Rgb = if b <= head { blend(p.lights[0], p.lights[1], u / at.max(0.05)) } else { blend(ground, p.ink, 0.30) };
        // near the playhead the bars ride the sound
        let near = 1.0 - (b as f32 - head as f32).abs() / 5.0;
        if near > 0.0 && app.playing {
            tall += near * s.level * h as f32 * 0.45;
        }
        if b == head {
            tall = tall.max(h as f32 * 0.7);
            color = p.ink;
        }
        let tall = tall.min(h as f32);
        for k in 0..h {
            let cover = (tall - k as f32).clamp(0.0, 1.0);
            let cover = if c.hard { cover.round() } else { cover };
            if cover > 0.0 {
                c.over((x + b * 2) as i32, (y + h - 1 - k) as i32, color, cover);
                if b == head {
                    c.over((x + b * 2 + 1) as i32, (y + h - 1 - k) as i32, color, cover);
                }
            }
        }
    }
}

/// The lyric being sung, if they're synced and wanted, in `w` cells: a longer one a part at a
/// time, moving on as it's sung.
pub fn sung(app: &App, w: usize) -> Option<String> {
    let (_, words) = app.light.lyrics.as_ref().filter(|_| app.light.words)?;
    let words = words.as_ref().filter(|w| w.synced)?;
    let now = app.position() + 150;
    let i = words.at(now)?;
    let (line, next) = (words.lines.get(i)?, words.lines.get(i + 1));
    let text = line.words.trim();
    if text.is_empty() || text == "♪" {
        return None;
    }
    let mut parts = record::wrap(text, w, usize::MAX);
    // through all of them a little early, so the last isn't gone as it comes
    let long = next.map_or(4000, |n| n.ms - line.ms).clamp(1, 12_000) * 9 / 10;
    let part = (now.saturating_sub(line.ms) as usize * parts.len() / long.max(1) as usize).min(parts.len() - 1);
    Some(parts.swap_remove(part))
}

pub fn draw_deck(f: &mut Frame, app: &mut App, area: Rect, th: &Theme) {
    let p = lights(&app.light, th);
    let rows = area.height.saturating_sub(2);
    let cover_w = app.art.columns(rows);
    let (cx, cy) = (area.x + 2, area.y + 1);
    let mut c = Canvas::new(area.width, area.height, p.ground);
    c.hard = app.light.glow.able;
    let now = app.now().cloned();

    // the cover's light on the wall behind: strongest beside it, breathing with the bass
    let s = app.light.sound.clone();
    if now.is_some() {
        app.light.glow.lit = Some(glow::Lit { deck: area, cover: Rect { x: cx, y: cy, width: cover_w, height: rows } });
    }
    // by the cell only where it can't be a picture (glow.rs)
    let strength = if app.light.glow.able || now.is_none() || !TRUECOLOR.load(std::sync::atomic::Ordering::Relaxed) { 0.0 } else { (if p.light { 0.28 } else { 0.42 }) * (0.82 + 0.30 * s.bass + 0.10 * s.beat) };
    if strength > 0.0 {
        let (mx, my) = ((cover_w + 2) as f32, 4.0 + rows as f32 * 1.6);
        let (w, h, c_h) = (c.w as f32, c.h as f32, c.h);
        c.fill(|x, y| {
            // by the cell: text sits on this, and wants one color under each letter. The first
            // and last lines have none, so there it can fade more finely
            let last = c_h - 4;
            let fy = if y < 4 || y >= last { (y / 2 * 2) as f32 + 1.0 } else { (y / 4 * 4) as f32 + 2.0 };
            let (x, y) = ((x / 2 * 2) as f32, fy);
            let d = (((x - mx) / w * 1.5).powi(2) + ((y - my) / h * 0.55).powi(2)).sqrt();
            // out of nothing at the top, the bottom and the left, so the light has no edges: not
            // under the title bar, nor where the deck ends
            let ease = |v: f32| { let v = v.clamp(0.0, 1.0); v * v * (3.0 - 2.0 * v) };
            let edge = ease(y / (h * 0.36)) * ease((h - y) / (h * 0.42)) * ease((x + 1.0) / 14.0);
            let a = strength * (-d * d * 3.2).exp() * edge;
            blend(p.ground, blend(p.lights[0], p.lights[1], (x / w * 1.6).min(1.0)), a)
        });
    }

    let tx = cx + if now.is_some() { cover_w + 3 } else { 0 };
    let tw = area.right().saturating_sub(tx + 2);
    let (wx, ww) = (((tx - area.x) * 2) as usize, tw as usize * 2);
    let Some(t) = now else {
        c.render(f.buffer_mut(), area, app.light.blocks);
        let hint = Line::from(vec![Span::styled("nothing playing", Style::new().fg(th.sub).bold()), Span::styled("    / search, or open something below", Style::new().fg(th.dim))]);
        over(f, hint, Rect { x: tx, y: area.y + area.height / 2, width: tw, height: 1 });
        return;
    };
    let pos = app.playhead().min(t.ms);
    let at = pos as f32 / t.ms.max(1) as f32;

    // by height: large type over artist, words, waveform and times; or plain lines
    let title_h = match rows { 9.. => 4, 7.. => 3, _ => 1 };
    let wave_h = if rows >= 7 { 2 } else { 1 };
    let title_y = 1;
    let sub_y = title_y + title_h;
    let words_y = sub_y + 1;
    let wave_y = if rows >= 5 { rows + 1 - 1 - wave_h } else { sub_y + 1 };
    // the modes sit at the right of the artist's line; the type may use the whole width
    // half blocks are too coarse for it at this size
    let big = (title_h > 1 && app.light.blocks == canvas::Blocks::Octants).then(|| lettering::fitted(short_title(&t.name), Weight::Black, ww * 9 / 10, title_h as usize * 4 - 2)).flatten();
    if let Some(m) = &big {
        let top = (title_y as usize * 4 + (title_h as usize * 4 - 1).saturating_sub(m.h)) as i32 - 1;
        // lit from the cover's side
        let ink = |x: usize, _: usize| blend(blend(p.ink, p.lights[0], 0.35), p.ink, (x as f32 / 90.0).min(1.0));
        c.ink(m, wx as i32, top, 1.0, ink);
    }
    waveform(&mut c, app, &p, (wx, wave_y as usize * 4, ww, wave_h as usize * 4), at);
    c.render(f.buffer_mut(), area, app.light.blocks);
    app.hits.push((Rect { x: tx, y: area.y + wave_y, width: tw, height: wave_h }, Hot::Seek(tx, tw)));

    if !app.art.draw(f, t.cover.as_deref(), cx, cy, rows) {
        wall::blank_cover(f, app, Rect { x: cx, y: cy, width: cover_w, height: rows }, &t.name, false, th);
    }
    app.hits.push((Rect { x: cx, y: cy, width: cover_w, height: rows }, Hot::Stage));

    let row = |dy: u16| Rect { x: tx, y: area.y + dy, width: tw, height: 1 };
    let dim = Style::new().fg(th.dim);
    if big.is_none() {
        let y = title_y + title_h / 2;
        over(f, Line::from(vec![Span::styled(fit(&t.name, tw as usize), Style::new().fg(th.text).bold())]), row(y));
    }

    // whose, and from what; the modes and the volume at the right
    let lit = |on: bool| if on { Style::new().fg(th.accent).bold() } else { dim };
    let vol = app.vol_until.is_some_and(|u| Instant::now() < u);
    let mut right = vec![];
    if vol {
        right.extend(meter(10, app.vol_pct() as f64 / 100.0, false, th));
        right.push(Span::styled(format!(" {}%", app.vol_pct()), Style::new().fg(th.text)));
    } else {
        // just the signs where the names would push the artist out
        let (shuffle, repeat, one) = if tw < 56 { ("⇄", "↻", "↻1") } else { ("⇄ shuffle", "↻ repeat", "↻ repeat one") };
        right.push(Span::styled(shuffle, lit(app.shuffle)));
        right.push(Span::raw("   "));
        right.push(Span::styled(if app.repeat == Repeat::One { one } else { repeat }, lit(app.repeat != Repeat::Off)));
    }
    let rw = width(&right) as u16;
    let shuffle_w = right[0].width() as u16;
    let room = (tw as usize).saturating_sub(rw as usize + 3);
    let liked = app.liked.contains(&t.uri);
    let artists = fit(&t.artists, room.saturating_sub(3));
    let mut spans = vec![Span::styled(artists.clone(), Style::new().fg(th.accent).bold())];
    let rest = room.saturating_sub(Span::raw(&artists).width() + 3 + if liked { 3 } else { 0 });
    if rest >= 6 && !t.album.is_empty() {
        spans.push(Span::styled("   ", dim));
        spans.push(Span::styled(fit(&t.album, rest), Style::new().fg(th.sub)));
    }
    if liked {
        spans.push(Span::styled("  ♥", Style::new().fg(th.pink)));
    }
    over(f, Line::from(spans), row(sub_y));
    if tw > rw {
        over(f, Line::from(right), Rect { x: tx + tw - rw, width: rw, ..row(sub_y) });
        if !vol {
            app.hits.push((Rect { x: tx + tw - rw, width: shuffle_w, ..row(sub_y) }, Hot::Shuffle));
            app.hits.push((Rect { x: tx + tw - rw + shuffle_w + 3, width: rw - shuffle_w - 3, ..row(sub_y) }, Hot::Repeat));
        }
    }

    // the line being sung, where there's a row for it
    if rows >= 7
        && let Some(l) = sung(app, tw as usize)
    {
        over(f, Line::from(Span::styled(fit(&l, tw as usize), Style::new().fg(th.accent2).italic())), row(words_y));
    }

    // times, and what's next between them
    if rows >= 5 {
        let y = wave_y + wave_h;
        over(f, Line::from(Span::styled(mmss(pos), Style::new().fg(th.sub))), row(y));
        let total = mmss(t.ms);
        let w = total.len() as u16;
        over(f, Line::from(Span::styled(total, dim)), Rect { x: tx + tw.saturating_sub(w), width: w, ..row(y) });
        if let Some(n) = app.up_next().filter(|_| app.repeat != Repeat::One && tw > 40) {
            let name = fit(&format!("{} · {}", n.name, n.artists), (tw as usize).saturating_sub(30));
            let line = Line::from(vec![Span::styled("next  ", dim), Span::styled(name, Style::new().fg(th.sub))]);
            let lw = line.width() as u16;
            over(f, line, Rect { x: tx + (tw - lw) / 2, width: lw, ..row(y) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_lose_only_their_credits() {
        for (long, short) in [
            ("Healing", "Healing"),
            ("Umbrella (feat. JAY-Z)", "Umbrella"),
            ("If I Lose Myself - Alesso vs OneRepublic", "If I Lose Myself - Alesso vs OneRepublic"),
            ("Come Together - Remastered 2009", "Come Together"),
            ("(feat. nobody)", "(feat. nobody)"),
            ("İstanbul (feat. X)", "İstanbul (feat. X)"), // its lowercase is longer
        ] {
            assert_eq!(short_title(long), short);
        }
    }
}
