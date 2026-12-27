// Drawing the TUI: which room is open under the deck (the wall of covers, or a record), the
// status line, and what goes over them (the keys, the playlist picker); and the mini player for
// a terminal too small for any of it.

use crate::*;
use ratatui::layout::Rect;

/// Truncate to at most `max` terminal columns, ending in "…" when cut.
pub fn fit(s: &str, max: usize) -> String {
    use unicode_width::UnicodeWidthStr;
    if s.width() <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    // by grapheme, so an emoji and its variation selector (🗑️ is two chars) are kept or cut together
    let (mut out, mut w) = (String::new(), 0);
    for g in unicode_segmentation::UnicodeSegmentation::graphemes(s, true) {
        w += g.width();
        if w > max - 1 {
            break;
        }
        out.push_str(g);
    }
    out.trim_end().to_string() + "…"
}

/// The explicit mark: an E chip, one cell of reversed color (like Spotify's label). Plain ASCII,
/// so every terminal draws it one cell wide, which 🄴 isn't.
pub fn explicit_chip(color: Color) -> Span<'static> {
    Span::styled("E", Style::new().fg(color).add_modifier(ratatui::style::Modifier::REVERSED))
}

/// How often the spinner turns, and so how often the screen redraws while something loads.
pub const SPIN: Duration = Duration::from_millis(100);

/// A braille spinner's frame, for what's loading (the TUI redraws every SPIN while it does).
pub fn spinner() -> char {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    FRAMES[(START.get_or_init(Instant::now).elapsed().as_millis() / SPIN.as_millis()) as usize % FRAMES.len()]
}

/// `w` cells of a thick filled rule followed by a thin empty one, optionally with a knob.
pub fn meter(w: usize, ratio: f64, knob: bool, th: &Theme) -> Vec<Span<'static>> {
    let filled = ((ratio.clamp(0.0, 1.0) * w as f64).round() as usize).min(w);
    let (filled, knob) = if knob && w > 0 { (filled.min(w - 1), 1) } else { (filled, 0) };
    vec![
        Span::styled("━".repeat(filled), Style::new().fg(th.accent)),
        Span::styled("●".repeat(knob), Style::new().fg(th.accent)),
        Span::styled("─".repeat(w - filled - knob), Style::new().fg(th.dim)),
    ]
}

/// The selected row: the accent, softened into the background.
pub fn hl(th: &Theme, focused: bool) -> Style {
    let st = Style::new().bg(if focused { th.hl } else { th.deep });
    if focused { st.bold() } else { st }
}

pub fn bar_sym(th: &Theme) -> Span<'static> {
    Span::styled("▌", Style::new().fg(th.accent))
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let th = &theme(&app.light);
    let body = f.area();
    if body.width < MINI_W || body.height < MINI_H {
        // room for a deck of its own, when nothing's being looked for
        if body.height >= 7 && body.width >= 40 && app.input.is_none() && app.find.is_none() && !(app.focus == Focus::Tracks && app.view.search_query().is_some()) {
            let h = (body.height - 1).min(11);
            deck::draw_deck(f, app, Rect { height: h, y: body.y + (body.height - 1 - h) / 2, ..body }, th);
            draw_status(f, app, Rect { y: body.bottom() - 1, height: 1, ..body }, th);
        } else {
            draw_mini(f, app);
        }
        if let Some(p) = &app.picker {
            draw_picker(f, body, p, th);
        }
        return;
    }
    if app.light.stage.is_some() {
        stage::draw_stage(f, app, body, th);
    } else {
        let deck_h = match body.height {
            32.. => 9,
            25.. => 7,
            18.. => 5,
            _ => 3,
        };
        let [deck, room, status] = Layout::vertical([Constraint::Length(deck_h + 2), Constraint::Min(3), Constraint::Length(1)]).areas(body);
        deck::draw_deck(f, app, deck, th);
        let room = Rect { x: room.x + 2, width: room.width.saturating_sub(4), ..room };
        match app.focus {
            Focus::Playlists => wall::draw_wall(f, app, room, th),
            Focus::Tracks => record::draw_record(f, app, room, th),
        }
        draw_status(f, app, status, th);
    }
    if app.help {
        draw_help(f, body, app.light.stage.is_some(), th);
    }
    if let Some(p) = &app.picker {
        draw_picker(f, body, p, th);
    }
}

/// The bottom line: a prompt, an error or a notice at the left, and at the right the keys that
/// matter where you are.
pub fn draw_status(f: &mut Frame, app: &App, area: Rect, th: &Theme) {
    let dim = Style::new().fg(th.dim);
    let area = Rect { x: area.x + 2, width: area.width.saturating_sub(4), ..area };
    let bw = area.width as usize;
    let width = |spans: &[Span]| spans.iter().map(|s| s.width()).sum::<usize>();
    let keys = |ks: &[(&str, &str)]| -> Vec<Span<'static>> {
        ks.iter().flat_map(|(k, d)| [Span::styled(format!("   {k} "), Style::new().fg(th.sub).bold()), Span::styled(d.to_string(), dim)]).collect()
    };
    let mut right = if app.input.is_some() {
        keys(&[("⏎", "play"), ("tab", "browse"), ("esc", "back")])
    } else if app.find.is_some() {
        let (shown, total) = if app.focus == Focus::Playlists {
            (app.wall_indices().len(), if app.podcasts { app.shows.len() } else { app.playlists.len() })
        } else {
            (app.shown().len(), app.view.len())
        };
        vec![Span::styled(format!("{} of {}", num(shown), num(total)), dim)]
    } else if app.light.stage.is_some() {
        keys(&[("←→", "scene"), ("w", "words"), ("esc", "back"), ("?", "keys")])
    } else if app.focus == Focus::Playlists {
        keys(&[("⏎", "open"), ("/", "search"), ("z", "stage"), ("m", if app.podcasts { "playlists" } else { "podcasts" }), ("?", "keys")])
    } else {
        keys(&[("⏎", "play"), ("esc", "back"), ("/", "search"), ("z", "stage"), ("?", "keys")])
    };
    if app.sess.borrow().is_none() && !demo::on() {
        right.insert(0, Span::styled(format!("{} connecting", spinner()), dim));
    }
    if width(&right) + 30 > bw {
        right.clear();
    }
    let avail = bw.saturating_sub(width(&right) + 2);
    let left: Vec<Span> = if let Some(buf) = &app.input {
        prompt("search", th.accent, buf, avail, th)
    } else if let Some(buf) = &app.find {
        prompt("find", th.gold, buf, avail, th)
    } else if !app.status.is_empty() {
        vec![Span::styled(fit(&app.status, avail), Style::new().fg(th.err).bold())]
    } else if let Some((n, _)) = &app.note {
        vec![Span::styled(fit(n, avail), Style::new().fg(th.accent))]
    } else {
        // where the cursor is
        let (n, of) = match app.focus {
            _ if app.light.stage.is_some() => (0, 0),
            Focus::Playlists => (0, 0),
            Focus::Tracks if app.view.info.is_some() => (0, 0),
            Focus::Tracks => (app.tr_state.selected().unwrap_or(0) + 1, app.shown().len()),
        };
        if of > 0 { vec![Span::styled(format!("{} / {}", num(n.min(of)), num(of)), dim)] } else { vec![] }
    };
    f.render_widget(Paragraph::new(Line::from(left)), area);
    f.render_widget(Paragraph::new(Line::from(right).right_aligned()), area);
}

/// `?`: every key, by what it's for, over the middle of the screen.
fn draw_help(f: &mut Frame, area: Rect, stage: bool, th: &Theme) {
    use ratatui::widgets::{BorderType, Borders, Clear};
    const GROUPS: [(&str, &[(&str, &str)]); 5] = [
        ("play", &[("space", "pause"), ("n p", "next, previous"), (", .", "seek 10s"), ("+ -", "volume"), ("s", "shuffle"), ("r", "repeat"), ("P", "play list / tile"), ("e", "add to the queue"), ("Q", "up next"), ("x", "take off the queue")]),
        ("find", &[("/", "search"), ("ctrl+f", "filter list / wall"), ("a A", "album, artist"), ("R", "song radio"), ("o", "what's playing"), ("m", "podcasts"), ("v", "sort, or view"), ("f", "albums, singles")]),
        ("keep", &[("L", "like"), ("t", "add to playlists"), ("*", "pin a playlist"), ("y", "copy link")]),
        ("move", &[("↑↓←→ hjkl", "around"), ("enter", "open, play"), ("esc [ ]", "back, forward"), ("tab", "wall, or section"), ("g M G", "top, middle, end"), ("ctrl+d u", "page / clear line")]),
        ("look", &[("z", "the Stage"), ("w", "words"), ("1-7 ←→", "its scenes"), ("ctrl+t", "colors"), ("d", "detach, playing on"), ("q", "quit spot")]),
    ];
    const COL: usize = 30;
    let cols = ((area.width as usize).saturating_sub(6) / COL).clamp(1, 3);
    // fill the columns one group at a time, each into the shortest
    let mut columns: Vec<Vec<Line>> = vec![vec![]; cols];
    for (name, keys) in GROUPS {
        let c = columns.iter_mut().min_by_key(|c| c.len()).expect("a column");
        if !c.is_empty() {
            c.push(Line::default());
        }
        c.push(Line::from(Span::styled(format!("{:>10}  {name}", ""), Style::new().fg(th.accent2).bold())));
        for (k, d) in keys {
            c.push(Line::from(vec![Span::styled(format!("{k:>10}  "), Style::new().fg(th.accent).bold()), Span::styled(d.to_string(), Style::new().fg(th.sub))]));
        }
    }
    let h = (columns.iter().map(Vec::len).max().unwrap_or(0) as u16 + 4).min(area.height);
    let w = ((cols * COL) as u16 + 4).min(area.width);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let title = if stage { " keys · the Stage's play keys are the same " } else { " keys " };
    let block = Block::new().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::new().fg(th.accent)).title(Span::styled(title, Style::new().fg(th.text).bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    for (i, c) in columns.into_iter().enumerate() {
        let at = Rect { x: inner.x + (i * COL) as u16, y: inner.y + 1, width: (COL as u16).min(inner.width.saturating_sub((i * COL) as u16)), height: inner.height.saturating_sub(1) };
        f.render_widget(Paragraph::new(c), at);
    }
}

/// A liked song's heart: Liked Songs' pink, faded part way into the background (or into the
/// theme's dim, when the terminal doesn't say what its background is).
pub fn liked_heart(th: &Theme) -> Style {
    match (bg_hex().or_else(|| rgb_hex(th.dim)), rgb_hex(th.pink)) {
        (Some(bg), Some(pink)) => Style::new().fg(hex_rgb(mix(bg, pink, 0.55))),
        _ => Style::new().fg(th.pink),
    }
}

/// The `t` picker, a box in `area`: the song, the filter, then Liked Songs and their playlists,
/// each marked ✓ if the song's in it, and + or − where tab marked it to be added or taken out.
fn draw_picker(f: &mut Frame, area: ratatui::layout::Rect, p: &Picker, th: &Theme) {
    use ratatui::widgets::{BorderType, Borders, Clear};
    let shown = p.shown();
    let w = area.width.saturating_sub(4).min(58);
    let h = (shown.len().max(1) as u16 + 8).min(area.height.saturating_sub(2));
    if w < 24 || h < 9 {
        return;
    }
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    let dim = Style::new().fg(th.dim);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .title(Span::styled(" add to ", Style::new().fg(th.accent).bold()));
    let inner = block.inner(r);
    f.render_widget(Clear, r);
    f.render_widget(block, r);
    let iw = inner.width as usize;
    let song_label = fit(&format!("{} — {}", p.track.name, p.track.artists), iw.saturating_sub(4));
    let mut lines = vec![
        Line::from(Span::styled(format!("  {song_label}"), Style::new().fg(th.sub))),
        Line::raw(""),
        Line::from(prompt("  /", th.accent, &p.filter, iw.saturating_sub(2), th)),
        Line::raw(""),
    ];
    // the rows, scrolled to keep the cursor in view, then a blank line and the keys
    let room = (inner.height as usize).saturating_sub(lines.len() + 2);
    let first = p.sel.saturating_sub(room.saturating_sub(1));
    for (n, &i) in shown.iter().enumerate().skip(first).take(room) {
        let row = &p.rows[i];
        let on = n == p.sel;
        let (mark, ms) = match (row.has, row.marked) {
            (true, false) => ("✓", Style::new().fg(th.accent)),
            (false, true) => ("+", Style::new().fg(th.gold).bold()),
            (true, true) => ("−", Style::new().fg(th.err).bold()),
            (false, false) => (" ", dim),
        };
        let heart = row.dest.id.is_none();
        let name_style = if heart { Style::new().fg(th.pink) } else { Style::new().fg(th.text) };
        // the heart gets a cell of its own and room after it: fonts draw ♥ wider than a cell
        let name = fit(&row.dest.name, iw.saturating_sub(10));
        let pad = iw.saturating_sub(6 + Span::raw(&name).width() + 3); // the bar and heart, the name, the mark
        let mut spans = vec![
            Span::styled(if on { "┃" } else { " " }, Style::new().fg(th.accent)),
            Span::styled(if heart { "  ♥  " } else { "     " }, name_style),
            Span::styled(name, if on { name_style.bold() } else { name_style }),
            Span::raw(" ".repeat(pad)),
            Span::styled(mark, ms),
            Span::raw("  "),
        ];
        if on {
            let bg = match (bg_hex(), rgb_hex(th.hl)) {
                (Some(s), Some(h)) => hex_rgb(mix(s, h, 0.75)),
                _ => th.hl,
            };
            spans = spans.into_iter().map(|s| { let st = s.style.bg(bg); s.style(st) }).collect();
        }
        lines.push(Line::from(spans));
    }
    if shown.is_empty() {
        lines.push(Line::from(Span::styled("      no playlist matches", dim)));
    }
    f.render_widget(Paragraph::new(lines), inner);
    // what enter will do
    let marked = p.rows.iter().filter(|r| r.marked).count();
    let enter = match (marked, shown.get(p.sel).map(|&i| &p.rows[i])) {
        (0, Some(r)) if r.has => "⏎ remove",
        (0, Some(_)) => "⏎ add",
        (0, None) => "",
        _ => "⏎ apply",
    };
    let hint = format!(" tab mark · {enter} · esc  ");
    let foot = Rect { y: inner.y + inner.height.saturating_sub(1), height: 1, ..inner };
    f.render_widget(Paragraph::new(Line::from(Span::styled(hint, dim)).right_aligned()), foot);
}

/// Below either of these the full layout gives way to the mini player: what's playing, and search.
pub const MINI_W: u16 = 60;
pub const MINI_H: u16 = 12;

/// The mini player, for a terminal tucked in a corner: the song, its artist and progress, and a
/// line for search (or what's next). With room, a search's results show between them, a line each.
fn draw_mini(f: &mut Frame, app: &mut App) {
    let th = &theme(&app.light);
    let dim = Style::new().fg(th.dim);
    let area = f.area();
    let w = area.width as usize;
    let mark = if app.playing { "▶" } else { "‖" };
    let cur = app.now();
    let searching = app.input.is_some() || app.view.search_query().is_some();
    // rows above the prompt line: the player takes three, or one while results want the room
    let rows = area.height.saturating_sub(1);
    let results_h = if searching && rows >= 4 { rows - 1 } else { 0 };
    let np_h = (rows - results_h).min(3);
    // with nothing between, the song sits in the middle of the spare lines
    let top = if results_h == 0 { (rows - np_h) / 2 } else { 0 };
    let line = |y: u16| Rect { x: area.x, y: area.y + y, width: area.width, height: 1 };
    let np_line = |y: u16| line(top + y);

    // the song: one line (title · artist) when squeezed, else title / artist / bar
    match cur {
        Some(t) if np_h == 1 => {
            let room = w.saturating_sub(3);
            let name = fit(&t.name, room);
            let mut spans = vec![Span::styled(format!("{mark} "), Style::new().fg(th.accent).bold()), Span::styled(name.clone(), Style::new().fg(th.text).bold())];
            let rest = room.saturating_sub(Span::raw(&name).width() + 3);
            if rest >= 4 {
                spans.push(Span::styled(" · ", dim));
                spans.push(Span::styled(fit(&t.artists, rest), Style::new().fg(th.sub)));
            }
            f.render_widget(Paragraph::new(Line::from(spans)), np_line(0));
        }
        Some(t) if np_h > 0 => {
            let title = vec![
                Span::styled(format!("{mark} "), Style::new().fg(th.accent).bold()),
                Span::styled(fit(&t.name, w.saturating_sub(2)), Style::new().fg(th.text).bold()),
            ];
            f.render_widget(Paragraph::new(Line::from(title)), np_line(0));
            if np_h >= 2 {
                f.render_widget(Paragraph::new(Span::styled(format!("  {}", fit(&t.artists, w.saturating_sub(2))), Style::new().fg(th.sub))), np_line(1));
            }
            if np_h >= 3 {
                let (pos, len) = (app.position().min(t.ms), t.ms);
                let rt = Span::styled(format!(" {}", mmss(len)), dim);
                let lt = Span::styled(format!("{} ", mmss(pos)), dim);
                let ratio = if len > 0 { pos as f64 / len as f64 } else { 0.0 };
                let mut spans = vec![Span::raw("  "), lt];
                let used = 2 + spans[1].width() + rt.width();
                spans.extend(meter(w.saturating_sub(used), ratio, true, th));
                spans.push(rt);
                f.render_widget(Paragraph::new(Line::from(spans)), np_line(2));
            }
        }
        _ if np_h > 0 => f.render_widget(Paragraph::new(Span::styled("  nothing playing", dim)), np_line(0)),
        _ => {}
    }

    // a search's results, a line each
    if results_h > 0 {
        let area = Rect { x: area.x, y: area.y + np_h, width: area.width, height: results_h };
        if app.view.info.is_some() {
            app.grid_cols.set(1);
            let playing = app.now().map(|t| t.uri.clone());
            record::draw_overview(f, app, area, true, playing, true);
        } else {
            draw_mini_list(f, app, area);
        }
    }

    // the bottom line: the search prompt, an error or notice, or what's next
    let bottom = line(area.height.saturating_sub(1));
    let spans = if let Some(buf) = &app.input {
        prompt("/", th.accent, buf, w, th)
    } else if let Some(buf) = &app.find {
        prompt("find", th.gold, buf, w, th)
    } else if !app.status.is_empty() {
        vec![Span::styled(fit(&app.status, w), Style::new().fg(th.err).bold())]
    } else if let Some((n, _)) = &app.note {
        vec![Span::styled(fit(n, w), Style::new().fg(th.accent))]
    } else if let Some(n) = app.now().filter(|_| app.repeat != Repeat::One).and_then(|_| app.up_next()) {
        vec![Span::styled("next ", dim), Span::styled(fit(&n.name, w.saturating_sub(5)), dim)]
    } else {
        vec![Span::styled("/ search", dim)]
    };
    f.render_widget(Paragraph::new(Line::from(spans)), bottom);
}

/// A list in the mini player while a search is typed: name · whose, the cursor's highlighted.
fn draw_mini_list(f: &mut Frame, app: &mut App, area: ratatui::layout::Rect) {
    let th = &theme(&app.light);
    let dim = Style::new().fg(th.dim);
    let shown = app.shown();
    let total = shown.len();
    if total == 0 {
        let l = if app.view.loading { Line::from(Span::styled(" searching…", dim)) } else { record::empty_line(app, th) };
        f.render_widget(Paragraph::new(l), area);
        return;
    }
    let h = area.height as usize;
    let sel = app.tr_state.selected().map(|s| s.min(total - 1));
    let mut off = app.tr_off.min(total.saturating_sub(h));
    if let Some(s) = sel {
        off = off.min(s).max((s + 1).saturating_sub(h));
    }
    let w = (area.width as usize).saturating_sub(1);
    let sel_bg = Style::new().bg(th.hl).bold();
    let mut lines = vec![];
    for r in off..(off + h).min(total) {
        let Some(i) = shown.get(r) else { break };
        let (name, sub) = if app.view.kind == Kind::Tracks {
            let t = &app.view.tracks[i];
            (t.name.as_str(), t.artists.as_str())
        } else {
            let l = &app.view.links[i];
            (l.name.as_str(), l.sub.as_str())
        };
        let here = sel == Some(r);
        let name = fit(name, w);
        let mut spans = vec![Span::styled(if here { "┃" } else { " " }, Style::new().fg(th.accent)), Span::styled(name.clone(), Style::new().fg(th.text))];
        let rest = w.saturating_sub(Span::raw(&name).width() + 3);
        if rest >= 4 {
            spans.push(Span::styled(" · ", dim));
            spans.push(Span::styled(fit(sub, rest), Style::new().fg(th.sub)));
        }
        if here {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            spans.push(Span::raw(" ".repeat(w + 1 - used.min(w + 1))));
            spans = spans.into_iter().map(|s| s.patch_style(sel_bg)).collect();
        }
        lines.push(Line::from(spans));
    }
    app.tr_off = off;
    f.render_widget(Paragraph::new(lines), area);
}

/// A one-line text prompt: colored label, the end of the text (so the cursor stays in view), a caret.
pub fn prompt(label: &str, color: Color, buf: &str, avail: usize, th: &Theme) -> Vec<Span<'static>> {
    let avail = avail.saturating_sub(label.len() + 3);
    let text = buf.chars().rev().scan(0, |w, c| {
        *w += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        (*w <= avail).then_some(c)
    });
    let text: String = text.collect::<Vec<_>>().into_iter().rev().collect();
    vec![
        Span::styled(format!("{label} "), Style::new().fg(color).bold()),
        Span::styled(text, Style::new().fg(th.text)),
        Span::styled("▏", Style::new().fg(color)),
    ]
}

#[cfg(test)]
mod fit_tests {
    use super::fit;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn fit_counts_wide_glyphs_as_drawn() {
        assert_eq!(fit("🗑️", 4), "🗑️");
        for max in 1..12 {
            for s in ["🗑️🗑️🗑️🗑️ trash", "日本語のプレイリスト", "e33 soundtrack but only"] {
                assert!(fit(s, max).width() <= max, "{s:?} at {max}: {:?}", fit(s, max));
            }
        }
        assert_eq!(fit("🗑️🗑️🗑️", 4), "🗑️…");
    }
}
