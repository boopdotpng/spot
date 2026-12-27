// The open list, as a record out of its sleeve: its cover large at the left with what it is, and
// its songs beside it. An artist's page and a search are laid out in sections of rows and cards.

use crate::{deck::dancer, *};
use ratatui::{layout::Rect, widgets::HighlightSpacing};

/// The open list's own cover: a playlist's, an album's, an artist's portrait, a search's top hit.
fn sleeve(app: &App) -> Option<String> {
    let v = &app.view;
    let first = || v.tracks.first().and_then(|t| t.cover.clone());
    if let Some(p) = app.playlists.iter().find(|p| p.key() == v.key) {
        return p.image.clone().or_else(first);
    }
    if v.artist.is_some() {
        return v.portrait.clone().or_else(|| v.info.as_ref().and_then(|i| i.portrait.clone())).or_else(first);
    }
    if is_show(&v.key) {
        return app.shows.iter().find(|s| s.uri == v.key).and_then(|s| s.image.clone()).or_else(first);
    }
    v.hit.as_ref().and_then(|h| h.link.image.clone()).or_else(first)
}

/// What the open list is, a line each: whose, how much of it, how it's sorted.
fn about(app: &App) -> Vec<String> {
    let v = &app.view;
    let mut out = vec![];
    if let Some(by) = &v.by {
        out.push(by.names.clone());
    }
    if v.loading && v.len() == 0 || v.key.is_empty() || v.info.is_some() {
        return out;
    }
    if v.kind == Kind::Tracks {
        if let Some(what) = v.about.first().filter(|_| v.key.starts_with("spotify:album:")) {
            out.push(what.clone());
        }
        out.push(format!("{} · {}", plural(v.len(), "song"), hours(v.tracks.iter().map(|t| t.ms).sum())));
        if app.dated() && app.sort != Sort::List {
            out.push(if app.sort == Sort::Newest { "newest added first" } else { "oldest added first" }.into());
        }
    } else {
        let what = match v.kind {
            Kind::Artists => "artist",
            Kind::Shows => "podcast",
            _ if v.artist.is_some() && v.filter == Releases::All => "release",
            _ if v.artist.is_some() && v.filter == Releases::Singles => "single",
            _ => "album",
        };
        out.push(plural(v.len(), what));
    }
    out
}

pub fn draw_record(f: &mut Frame, app: &mut App, area: Rect, th: &Theme) {
    let dim = Style::new().fg(th.dim);
    let title = app.view.title.clone();
    let lines = about(app);
    // the sleeve takes up to a third of the width, and leaves room under it for what it is
    let rows = area.height.saturating_sub(5).min(15);
    let rows = (4..=rows).rev().find(|&r| app.art.columns(r) as usize * 3 <= area.width as usize).unwrap_or(0);
    let beside = rows >= 5 && area.width >= 84;
    let list = if beside {
        let w = app.art.columns(rows);
        let url = sleeve(app);
        if !app.art.draw(f, url.as_deref(), area.x, area.y, rows) {
            wall::blank_cover(f, app, Rect { width: w, height: rows, ..area }, &title, app.view.key == "liked", th);
        }
        let mut y = area.y + rows + 1;
        let mut say = |s: String, style: Style| {
            if y < area.bottom() {
                f.render_widget(Paragraph::new(Span::styled(fit(&s, w as usize), style)), Rect { x: area.x, y, width: w, height: 1 });
                y += 1;
            }
        };
        for l in wrap(&title, w as usize, 2) {
            say(l, Style::new().fg(th.text).bold());
        }
        for (i, l) in lines.into_iter().enumerate() {
            say(l, Style::new().fg(if i == 0 { th.sub } else { th.dim }));
        }
        // an artist's story, as much as fits
        let bio = app.view.info.as_ref().filter(|_| app.view.artist.is_some()).map(|i| i.bio.clone()).unwrap_or_default();
        let left = area.bottom().saturating_sub(y + 1) as usize;
        if left >= 3 && !bio.trim().is_empty() {
            let lines: Vec<Line> = wrap(&bio, w as usize, left).into_iter().map(|l| Line::from(Span::styled(l, dim))).collect();
            f.render_widget(Paragraph::new(lines), Rect { x: area.x, y: y + 1, width: w, height: left as u16 });
        }
        Rect { x: area.x + w + 3, width: area.width.saturating_sub(w + 3), ..area }
    } else {
        let what = lines.join(" · ");
        let room = (area.width as usize).saturating_sub(Span::raw(&title).width() + 3);
        let head = Line::from(vec![Span::styled(fit(&title, area.width as usize), Style::new().fg(th.accent).bold()), Span::raw("   "), Span::styled(if room > 8 { fit(&what, room) } else { String::new() }, dim)]);
        f.render_widget(Paragraph::new(head), Rect { height: 1, ..area });
        Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area }
    };
    draw_list(f, app, list, th);
}

/// `s` in at most `n` lines of `w`, broken at spaces, the last cut with "…".
pub fn wrap(s: &str, w: usize, n: usize) -> Vec<String> {
    let width = |s: &str| Span::raw(s).width();
    let mut out: Vec<String> = vec![String::new()];
    for word in s.split_whitespace() {
        let last = out.last_mut().expect("never empty");
        if last.is_empty() || width(last) + 1 + width(word) <= w || out.len() == n {
            let last = out.last_mut().expect("never empty");
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        } else {
            out.push(word.into());
        }
    }
    out.iter().map(|l| fit(l, w)).collect()
}

fn draw_list(f: &mut Frame, app: &mut App, inner: Rect, th: &Theme) {
    let dim = Style::new().fg(th.dim);
    // the last column's for the scrollbar
    let table_area = Rect { width: inner.width.saturating_sub(2), ..inner };
    // an artist's overview or a search of everything is laid out in cards, as many to a line as fit
    let overview = app.view.info.is_some();
    app.grid_cols.set(if overview { ((table_area.width as usize + CARD_GAP) / (CARD_W + CARD_GAP)).clamp(1, 6) } else { 1 });
    let tracks = app.view.kind == Kind::Tracks;
    // by uri: a list refreshed from the cache can have shifted under the queue's copy
    let playing_uri = app.now().filter(|_| app.queued.is_some() || app.queue.as_ref().is_some_and(|q| q.key == app.view.key) || overview).map(|t| t.uri.clone());
    let total = app.shown().len();
    if overview {
        draw_overview(f, app, table_area, true, playing_uri, false);
        return;
    }
    if total == 0 {
        let line = if app.view.loading { Line::from(Span::styled(format!(" {} loading", spinner()), dim)) } else if app.view.key.is_empty() { Line::default() } else { empty_line(app, th) };
        f.render_widget(Paragraph::new(line), Rect { height: 1.min(table_area.height), ..table_area });
        return;
    }
    let playing_uri = playing_uri.as_deref();
    let (mut art, mut hits) = (std::mem::take(&mut app.art), std::mem::take(&mut app.hits));
    let off = list_rows(f, app, table_area, th, tracks, playing_uri, &mut art, &mut hits);
    (app.art, app.hits) = (art, hits);
    app.tr_off = off;
}

/// The rows that fit, from wherever keeps the cursor in view: that first row is returned.
#[allow(clippy::too_many_arguments)]
fn list_rows(f: &mut Frame, app: &App, table_area: Rect, th: &Theme, tracks: bool, playing_uri: Option<&str>, art: &mut art::Art, hits: &mut Vec<(Rect, Hot)>) -> usize {
    let dim = Style::new().fg(th.dim);
    let shown = app.shown();
    let total = shown.len();
    let sel = app.tr_state.selected().map(|s| s.min(total.saturating_sub(1)));
    // Build only the rows that fit: ratatui would otherwise lay out every row of a 10k-song list each frame.
    let height = table_area.height.saturating_sub(1) as usize;
    let mut off = app.tr_off.min(total.saturating_sub(height));
    // multi-disc albums get a "disc n" line above each disc's first song, set off by a blank
    // line unless it's at the top; they take lines but aren't rows you can select
    // up next likewise, around the queue and the list after it
    let up_next = app.view.key == QUEUE_KEY;
    let queued = app.upnext.len();
    let discs = up_next || tracks && app.view.key.starts_with("spotify:album:") && app.view.tracks.iter().any(|t| t.disc > 1);
    let disc_of = |r: usize| shown.get(r).map_or(0, |i| if up_next { usize::from(i >= queued) } else { app.view.tracks[i].disc as usize });
    let disc_title = |r: usize| match (up_next, disc_of(r), &app.queue) {
        (false, disc, _) => format!("disc {disc}"),
        (true, 0, _) => "queue".into(),
        (true, _, Some(q)) => format!("then {}", q.name),
        (true, _, None) => "then".into(),
    };
    let starts_disc = |r: usize| discs && (r == 0 || disc_of(r) != disc_of(r - 1));
    // lines above row r's song when the window starts at `off`
    let above = |r: usize, off: usize| if !starts_disc(r) { 0 } else if r == off { 1 } else { 2 };
    if let Some(s) = sel {
        off = table_offset(off, s, height, starts_disc);
    }
    // only albums are numbered; elsewhere the column holds just the playing mark
    let numbered = tracks && app.view.key.starts_with("spotify:album:");
    let num_w = if numbered { num(app.view.len().max(1)).len() as u16 } else { 1 };
    // room for an album column, which an album's own songs don't need
    let wide = table_area.width >= 90 && !numbered;
    // episodes: the show, its date, and what's left of it
    let episodes = app.view.tracks.first().is_some_and(Track::is_episode);
    let time_w = if episodes { 11 } else { 5 };
    let by_added = app.dated() && app.sort != Sort::List;
    let today = now_secs();
    let (cols, labels): (Vec<Constraint>, &[&str]) = match (tracks, wide) {
        (true, true) => (
            vec![Constraint::Length(num_w), Constraint::Fill(4), Constraint::Fill(3), Constraint::Fill(3), Constraint::Length(time_w)],
            // sorted by date added, that's the column instead of the album
        if episodes { &["", "title", "show", "date", "time"] } else if by_added { &["", "title", "artist", "added", "time"] } else { &["", "title", "artist", "album", "time"] },
        ),
        (true, false) => (
            vec![Constraint::Length(num_w), Constraint::Fill(3), Constraint::Fill(2), Constraint::Length(time_w)],
            if episodes { &["", "title", "show", "time"] } else { &["", "title", "artist", "time"] },
        ),
        (false, _) => (vec![Constraint::Length(num_w), Constraint::Fill(3), Constraint::Fill(2)], &["", "name", "details"]),
    };
    // a narrow last column with a heart for each liked song (not in Liked Songs itself, nor
    // a list of episodes)
    let heart_col = tracks && !episodes && app.view.key != "liked";
    let mut cols = cols;
    let labels: Vec<&str> = labels.iter().copied().chain(heart_col.then_some("")).collect();
    if heart_col {
        // two cells for a one-cell heart: fonts draw ♥ wider than a cell, and the overhang
        // has to land inside the row's highlight
        cols.push(Constraint::Length(2));
    }
    let heart = liked_heart(th);
    // a list of many albums' songs shows each one's cover, a row tall
    let thumb_w = if numbered { 0 } else { art.columns(1) };
    const GAP: u16 = 2;
    // the selection bar takes the first cell
    let shift = if thumb_w > 0 { thumb_w + 1 } else { 0 };
    let table_area = Rect { x: table_area.x + shift, width: table_area.width.saturating_sub(shift), ..table_area };
    let cols_area = Rect { x: table_area.x + 1, width: table_area.width.saturating_sub(1), ..table_area };
    let w: Vec<usize> = Layout::horizontal(cols.clone()).spacing(GAP).split(cols_area).iter().map(|r| r.width as usize).collect();
    let cell = |s: &str, k: usize, style: Style| Cell::from(fit(s, w[k])).style(style);
    let numcell = |i: usize, playing: bool, style: Style| {
        let s = if playing { dancer(app) } else if numbered { num(i + 1) } else { String::new() };
        Cell::from(Line::from(s).right_aligned()).style(style)
    };
    let row = |i: usize| {
        if !tracks {
            let l = &app.view.links[i];
            return Row::new([
                numcell(i, false, dim),
                cell(&l.name, 1, Style::new().fg(th.text)),
                cell(&l.sub, 2, Style::new().fg(th.sub)),
            ]);
        }
        let t = &app.view.tracks[i];
        let playing = Some(t.uri.as_str()) == playing_uri;
        let (time_text, heard) = if t.is_episode() { episode_time(t.ms, app.progress.get(&t.uri).copied()) } else { (mmss(t.ms), false) };
        let [n, name, artist, album, time] = if playing {
            let a = Style::new().fg(th.accent);
            [a.bold(), a.bold(), a, a, a]
        } else if heard {
            [Style::new().fg(th.dim); 5]
        } else {
            [th.dim, th.text, th.sub, th.dim, th.dim].map(|c| Style::new().fg(c))
        };
        let title = if t.explicit {
            let line = Line::from(vec![Span::raw(fit(&t.name, w[1].saturating_sub(2))), Span::raw(" "), explicit_chip(if playing { th.accent } else { th.dim })]);
            Cell::from(line).style(name)
        } else {
            cell(&t.name, 1, name)
        };
        let mut cells = vec![numcell(i, playing, n), title, cell(&t.artists, 2, artist)];
        if wide {
            cells.push(if by_added { cell(&added(t.added, today), 3, album) } else { cell(&t.album, 3, album) });
        }
        cells.push(Cell::from(Line::from(time_text).right_aligned()).style(time));
        if heart_col {
            cells.push(Cell::from(if app.liked.contains(&t.uri) { Span::styled("♥", heart) } else { Span::raw("") }));
        }
        Row::new(cells)
    };
    let disc_style = Style::new().fg(th.accent2).bold();
    let mut rows: Vec<Row> = Vec::with_capacity(height);
    let mut sel_line = None;
    let mut at: Vec<(usize, usize, usize)> = vec![]; // each row's line, its place in the list, and the song's
    for r in off..total {
        let Some(i) = shown.get(r) else { break };
        // a header needs its first song under it
        if rows.len() + 1 + above(r, off) > height {
            break;
        }
        if above(r, off) == 2 {
            rows.push(Row::new([""]));
        }
        if above(r, off) > 0 {
            rows.push(Row::new([Cell::from(""), Cell::from(disc_title(r))]).style(disc_style));
        }
        if sel == Some(r) {
            sel_line = Some(rows.len());
        }
        at.push((rows.len(), r, i));
        rows.push(row(i));
    }
    let header = Row::new(labels.iter().map(|&l| {
        let line = Line::from(l);
        Cell::from(if l == "time" { line.right_aligned() } else { line })
    }))
    .style(dim);
    let table = Table::new(rows, cols)
        .header(header)
        .column_spacing(GAP)
        .row_highlight_style(hl(th, true))
        .highlight_symbol(Line::from(bar_sym(th)))
        .highlight_spacing(HighlightSpacing::Always);
    let mut window = TableState::default().with_selected(sel_line);
    f.render_stateful_widget(table, table_area, &mut window);
    for &(line, r, i) in &at {
        let y = table_area.y + 1 + line as u16;
        hits.push((Rect { x: table_area.x - shift, y, width: table_area.width + shift, height: 1 }, Hot::Row(r)));
        if thumb_w > 0 {
            let url = if tracks { app.view.tracks[i].cover.clone() } else { app.view.links[i].image.clone() };
            art.draw(f, url.as_deref(), table_area.x - shift, y, 1);
        }
    }
    if total > height {
        use ratatui::widgets::{Scrollbar, ScrollbarOrientation, ScrollbarState};
        let area = Rect { x: table_area.right() + 1, y: table_area.y + 1, width: 1, height: height as u16 };
        let mut st = ScrollbarState::new(total - height + 1).position(off).viewport_content_length(height);
        // thumb only: a track line would read as a divider
        let sb = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(None)
            .thumb_symbol("▐")
            .thumb_style(dim);
        f.render_stateful_widget(sb, area, &mut st);
    }
    off
}

/// Keep the selection visible, examining at most one screen of songs even after a big jump.
fn table_offset(off: usize, selected: usize, height: usize, starts_disc: impl Fn(usize) -> bool) -> usize {
    let mut off = off.min(selected).max(selected.saturating_sub(height.saturating_sub(1)));
    let mut lines: usize = (off..=selected)
        .map(|r| 1 + if starts_disc(r) { if r == off { 1 } else { 2 } } else { 0 })
        .sum();
    while off < selected && lines > height {
        lines -= 1 + usize::from(starts_disc(off));
        off += 1;
        // A disc header at the top no longer needs a blank line above it.
        lines -= usize::from(starts_disc(off));
    }
    off
}

/// What an empty list says: why, when loading it failed (a search Spotify didn't answer reads
/// differently from one that found nothing).
pub fn empty_line(app: &App, th: &Theme) -> Line<'static> {
    match &app.view.failed {
        Some(e) => Line::from(vec![Span::styled(" couldn't load: ", Style::new().fg(th.err).bold()), Span::styled(e.clone(), Style::new().fg(th.err))]),
        None => Line::from(Span::styled(if app.view.search_query().is_some() { " no results" } else { " nothing here" }, Style::new().fg(th.dim))),
    }
}

/// A card's width on an overview, in cells, and the gap between cards.
pub const CARD_W: usize = 30;
pub const CARD_GAP: usize = 3;

/// An artist's overview or a search of everything: sections of songs and cards, laid out by
/// `App::blocks` (the cursor walks them with `grid_step`), scrolled to keep the cursor in view.
/// `compact`: no blank lines between sections (the mini player).
pub fn draw_overview(f: &mut Frame, app: &mut App, area: ratatui::layout::Rect, focused: bool, playing_uri: Option<String>, compact: bool) {
    use unicode_width::UnicodeWidthStr;
    let th = &theme(&app.light);
    let dim = Style::new().fg(th.dim);
    let width = area.width.saturating_sub(1) as usize; // the cursor's bar takes the first cell
    let sel = app.tr_state.selected();
    let all = app.view.is_search_all();
    let section_title = |s: Option<Section>| match s {
        None if all => "songs".to_string(),
        None => "popular".into(),
        // what it is leads its card's line ("Album · whose · 2020"): said here instead
        Some(Section::Top) => match app.view.hit.as_ref().and_then(|h| h.link.sub.split(" · ").next()).filter(|k| !k.is_empty()) {
            Some(kind) => format!("top result · {}", kind.to_lowercase()),
            None => "top result".into(),
        },
        Some(Section::Releases) if all => "albums".into(),
        Some(Section::Releases) => "albums".into(),
        Some(Section::Singles) => "singles".into(),
        Some(Section::Appears) if all => match app.view.hit.as_ref().and_then(|h| Some((h.by.as_ref()?, h.song.is_none() && h.link.uri.starts_with("spotify:artist:")))) {
            Some(((_, name), true)) => format!("latest from {name}"),
            Some(((_, name), false)) => format!("more by {name}"),
            None => "more".into(),
        },
        Some(Section::Appears) => "appears on".into(),
        Some(Section::Playlists) => "playlists".into(),
        Some(Section::Shows) => "podcasts".into(),
        Some(Section::Related) if all => "artists".into(),
        Some(Section::Related) => "fans also like".into(),
    };
    let sel_bg = {
        let st = Style::new().bg(match (bg_hex(), rgb_hex(th.hl)) {
            (Some(s), Some(h)) => hex_rgb(mix(s, h, if focused { 0.75 } else { 0.4 })),
            _ if focused => th.hl,
            _ => th.deep,
        });
        if focused { st.bold() } else { st }
    };
    // one stop as `w` cells of spans
    let stop = |i: usize, section: Option<Section>, w: usize, top: bool| -> Vec<Span<'static>> {
        let pad = |mut spans: Vec<Span<'static>>| {
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            spans.push(Span::raw(" ".repeat(w.saturating_sub(used))));
            spans
        };
        if section.is_none() {
            let Some(t) = app.view.tracks.get(i) else { return pad(vec![]) };
            let playing = playing_uri.as_deref() == Some(t.uri.as_str());
            let n = if playing { format!("{:>2} ", dancer(app)) } else { format!("{:>2} ", i + 1) };
            let time = format!(" {}", mmss(t.ms));
            let chip = if t.explicit { 2 } else { 0 };
            let room = w.saturating_sub(n.width() + time.width());
            let name = fit(&t.name, room.saturating_sub(chip));
            let rest = room.saturating_sub(name.width() + chip + 3);
            let mut spans = vec![
                Span::styled(n, if playing { Style::new().fg(th.accent).bold() } else { dim }),
                Span::styled(name, Style::new().fg(if playing { th.accent } else { th.text })),
            ];
            if t.explicit {
                spans.push(Span::raw(" "));
                spans.push(explicit_chip(if playing { th.accent } else { th.dim }));
            }
            if rest >= 6 {
                spans.push(Span::styled(" · ", dim));
                spans.push(Span::styled(fit(&t.artists, rest), Style::new().fg(th.sub)));
            }
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            spans.push(Span::raw(" ".repeat(w.saturating_sub(used + time.width()))));
            spans.push(Span::styled(time, dim));
            return spans;
        }
        let Some((s, l)) = app.card_at(i) else { return pad(vec![]) };
        // an artist's discography is a list: the year in a gutter (once per run of the same
        // year), the name, and what it is at the right ("album · 12 songs")
        if !all && matches!(s, Section::Releases | Section::Singles) {
            let (year, what) = match l.sub.split_once(' ') {
                Some((y, rest)) if y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()) => (y, rest),
                _ => ("", l.sub.as_str()),
            };
            let what = what.strip_prefix("single · ").unwrap_or(what);
            let again = !top && !year.is_empty() && i > 0 && app.card_at(i - 1).is_some_and(|(ps, p)| ps == s && p.sub.starts_with(year));
            let room = w.saturating_sub(6);
            let what_w = if room >= what.width() + 16 { what.width() } else { 0 };
            let name = fit(&l.name, room.saturating_sub(if what_w > 0 { what_w + 2 } else { 0 }));
            let gap = room.saturating_sub(name.width() + what_w);
            let mut spans = vec![Span::styled(format!("{:<4}  ", if again { "" } else { year }), dim), Span::styled(name, Style::new().fg(th.text)), Span::raw(" ".repeat(gap))];
            if what_w > 0 {
                spans.push(Span::styled(what.to_string(), dim));
            }
            return pad(spans);
        }
        let explicit = s == Section::Top && app.view.hit.as_ref().and_then(|h| h.song.as_ref()).is_some_and(|t| t.explicit);
        let chip = if explicit { 2 } else { 0 };
        let name = fit(&l.name, w.saturating_sub(chip));
        let rest = w.saturating_sub(name.width() + chip + 2);
        let mut spans = vec![Span::styled(name, Style::new().fg(th.text))];
        if explicit {
            spans.push(Span::raw(" "));
            spans.push(explicit_chip(th.dim));
        }
        // the top result's line without what it is, which its section's title says
        let about = if s == Section::Top { l.sub.split_once(" · ").map_or("", |(_, rest)| rest) } else { l.sub.as_str() };
        if rest >= 6 && !about.is_empty() {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(fit(about, rest), Style::new().fg(th.sub)));
        }
        pad(spans)
    };
    let mut lines: Vec<Line> = vec![];
    let mut sel_line = 0;
    // each stop's cover, a row tall, goes before it: where, and whose
    let thumb = if compact { 0 } else { app.art.columns(1) as usize + 1 };
    let mut stops: Vec<(usize, usize, usize, usize)> = vec![]; // line, cell, width, stop
    for (bi, b) in app.blocks().into_iter().enumerate() {
        // a search's first section is also set off from the title above it
        if (bi > 0 || all) && !compact {
            lines.push(Line::default());
        }
        lines.push(Line::from(Span::styled(format!(" {}", section_title(b.section)), Style::new().fg(th.accent2).bold())));
        let rows = b.len.div_ceil(b.cols);
        let cell_w = (width.saturating_sub(CARD_GAP * (b.cols - 1)) / b.cols).max(1);
        for line in 0..rows {
            let mut spans = vec![];
            for col in 0..b.cols {
                let off = if b.down { col * rows + line } else { line * b.cols + col };
                if off >= b.len {
                    break;
                }
                let i = b.start + off;
                let here = sel == Some(i);
                spans.push(Span::styled(if col == 0 { if here && focused { "┃" } else { " " } } else { "" }, Style::new().fg(th.accent)));
                if col > 0 {
                    spans.push(Span::raw(" ".repeat(CARD_GAP)));
                }
                let x = 1 + col * (cell_w + CARD_GAP);
                stops.push((lines.len(), x, cell_w, i));
                spans.push(Span::raw(" ".repeat(thumb.min(cell_w))));
                let cell = stop(i, b.section, cell_w.saturating_sub(thumb), line == 0);
                spans.extend(if here { cell.into_iter().map(|s| s.patch_style(sel_bg)).collect() } else { cell });
                if here {
                    sel_line = lines.len();
                }
            }
            lines.push(Line::from(spans));
        }
    }
    if lines.is_empty() {
        lines.push(if app.view.loading { Line::from(Span::styled(format!(" {} loading", spinner()), dim)) } else { empty_line(app, th) });
    }
    // keep the cursor's line in view, with its section's title when that fits
    let height = area.height as usize;
    let mut off = app.tr_off.min(lines.len().saturating_sub(height));
    if sel_line <= off {
        let titled = sel_line >= 1 && lines[sel_line - 1].spans.len() == 1;
        off = sel_line - usize::from(titled);
        // not scrolled by only the blank line above the first section
        if off == 1 && lines[0].spans.is_empty() {
            off = 0;
        }
    }
    if sel_line >= off + height {
        off = sel_line + 1 - height;
    }
    app.tr_off = off;
    let shown: Vec<Line> = lines.into_iter().skip(off).take(height).collect();
    f.render_widget(Paragraph::new(shown), area);
    for (line, x, w, i) in stops {
        if line < off || line >= off + height {
            continue;
        }
        let (x, y) = (area.x + x as u16, area.y + (line - off) as u16);
        app.hits.push((Rect { x, y, width: w as u16, height: 1 }, Hot::Row(i)));
        if thumb > 0 {
            let url = app.view.tracks.get(i).map(|t| t.cover.clone()).unwrap_or_else(|| app.card_at(i).and_then(|(_, l)| l.image));
            app.art.draw(f, url.as_deref(), x, y, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::table_offset;

    #[test]
    fn scrolling_matches_original_layout_with_and_without_disc_headers() {
        for discs in [false, true] {
            let starts_disc = |r: usize| discs && r.is_multiple_of(5);
            for height in 0..15 {
                for selected in 0..40 {
                    for old in 0..40 {
                        let mut expected = old.min(selected);
                        while expected < selected {
                            let lines: usize = (expected..=selected)
                                .map(|r| 1 + if starts_disc(r) { if r == expected { 1 } else { 2 } } else { 0 })
                                .sum();
                            if lines <= height { break; }
                            expected += 1;
                        }
                        assert_eq!(table_offset(old, selected, height, starts_disc), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn jumping_to_end_only_examines_one_screen() {
        let calls = std::cell::Cell::new(0);
        let off = table_offset(0, 100_000, 30, |_| {
            calls.set(calls.get() + 1);
            false
        });
        assert_eq!(off, 99_971);
        assert!(calls.get() <= 30);
    }
}
