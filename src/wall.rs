// The wall: everything you can put on, as covers. What was played lately along the top, then
// your playlists (or podcasts), moved through in two dimensions.

use crate::{canvas::{Canvas, blend}, deck::dancer, lettering::Weight, *};
use ratatui::layout::Rect;

const LINE_GAP: u16 = 1; // over each line of tiles: the picked one's frame, or a heading
const NAME: u16 = 1; // under each cover

/// A cover for what has none (Liked Songs, a new playlist, one still on its way): the light, and
/// a heart or its first letter.
pub fn blank_cover(f: &mut Frame, app: &App, area: Rect, name: &str, heart: bool, th: &Theme) {
    let p = lights(&app.light, th);
    let mut c = Canvas::new(area.width, area.height, p.ground);
    let (w, h) = (c.w as f32, c.h as f32);
    let pink = theme::rgb_hex(th.pink).map_or(p.lights[0], canvas::rgb);
    // each name its own mix, the same every time
    let seed = name.bytes().fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    let (a, b) = if heart { (pink, p.lights[1]) } else { (p.lights[seed % 5], p.lights[(seed / 5 + 1) % 5]) };
    let deep = if p.light { 0.35 } else { 0.45 };
    c.fill(|x, y| blend(p.ground, blend(a, b, (x as f32 / w + y as f32 / h) / 2.0), deep));
    if heart {
        let r = h.min(w) * 0.36;
        for y in 0..c.h {
            for x in 0..c.w {
                // the classic curve; hard edged, since a cell has only two colors to blend with
                let (u, v) = ((x as f32 + 0.5 - w / 2.0) / r, -(y as f32 + 0.5 - h / 2.0) / r + 0.12);
                let q = u * u + v * v - 0.72;
                if q * q * q - u * u * v * v * v < 0.0 {
                    c.set(x as i32, y as i32, p.ink);
                }
            }
        }
    } else if let Some(first) = name.chars().find(|c| c.is_alphanumeric())
        && let Some(m) = lettering::fitted(&first.to_uppercase().to_string(), Weight::Black, c.w * 6 / 10, c.h / 2)
    {
        c.ink(&m, ((c.w - m.w.min(c.w)) / 2) as i32, ((c.h - m.h.min(c.h)) / 2) as i32, 0.85, |_, _| p.ink);
    }
    c.render(f.buffer_mut(), area, app.light.blocks);
}

/// One tile to draw.
struct Tile {
    name: String,
    image: Option<String>,
    uri: String,
    hot: Hot,
}

impl App {
    /// Whether the wall is currently filtered by a non-empty `ctrl+f` query.
    pub fn wall_filtering(&self) -> bool {
        self.focus == Focus::Playlists && self.find.as_deref().is_some_and(|q| !q.trim().is_empty())
    }

    /// Indices into `playlists` (or `shows`) currently shown on the wall.
    pub fn wall_indices(&self) -> Vec<usize> {
        let len = if self.podcasts { self.shows.len() } else { self.playlists.len() };
        let Some(q) = self.find.as_deref().filter(|q| self.focus == Focus::Playlists && !q.trim().is_empty()) else {
            return (0..len).collect();
        };
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
        (0..len)
            .filter(|&i| {
                let name = if self.podcasts { self.shows[i].name.to_lowercase() } else { self.playlists[i].name.to_lowercase() };
                words.iter().all(|w| name.contains(w.as_str()))
            })
            .collect()
    }

    /// The selected playlist/show index in its source vec, if any matches are shown.
    pub fn wall_selected(&self) -> Option<usize> {
        let shown = self.wall_indices();
        if shown.is_empty() {
            return None;
        }
        let sel = if self.podcasts { self.sh_state.selected() } else { self.pl_state.selected() };
        sel.filter(|s| shown.contains(s)).or_else(|| shown.first().copied())
    }

    /// Position of the cursor within `wall_indices()`, and that vec's length.
    fn wall_list(&self) -> (Vec<usize>, usize) {
        let shown = self.wall_indices();
        let sel = if self.podcasts { self.sh_state.selected() } else { self.pl_state.selected() };
        let pos = sel.and_then(|s| shown.iter().position(|&x| x == s)).unwrap_or(0);
        (shown, pos)
    }

    /// How many of the recently played the wall shows: one line of them.
    pub fn lately(&self) -> usize {
        self.late_links().len()
    }

    /// Them: an album in place of several of its songs, and each cover once, since a line of
    /// the same picture says nothing.
    fn late_links(&self) -> Vec<Link> {
        if self.podcasts || self.wall_filtering() {
            return vec![];
        }
        let mut seen = HashSet::new();
        let links = launch::recent_links(&self.recent, &self.recent_albums, self.now().map(|t| t.uri.as_str())).into_iter();
        links.filter(|l| seen.insert(l.image.clone().unwrap_or_else(|| l.uri.clone()))).take(self.wall_cols).collect()
    }

    pub fn wall_pick(&mut self, i: usize) {
        let state = if self.podcasts { &mut self.sh_state } else { &mut self.pl_state };
        state.select(Some(i));
        self.late = None;
    }

    /// Move the wall's cursor: tile to tile, and line to line, keeping its column.
    pub fn wall_move(&mut self, dx: isize, dy: isize) {
        let (shown, at) = self.wall_list();
        let n = shown.len();
        let (cols, lately) = (self.wall_cols.max(1), self.lately());
        match (self.late.map(|i| i.min(lately.saturating_sub(1))), dx.signum(), dy.signum()) {
            (Some(i), 0, 1) if n > 0 => self.wall_pick(shown[i.min(n - 1)]),
            (Some(i), 1, _) if i + 1 < lately => self.late = Some(i + 1),
            (Some(_), 1, _) if n > 0 => self.wall_pick(shown[0]),
            (Some(i), -1, _) => self.late = Some(i.saturating_sub(1)),
            (Some(_), ..) => {}
            (None, 0, -1) if at < cols && lately > 0 => self.late = Some(at.min(lately - 1)),
            (None, 0, -1) if at >= cols => self.wall_pick(shown[at - cols]),
            (None, -1, _) if at == 0 && lately > 0 => self.late = Some(lately - 1),
            (None, -1, _) if n > 0 => self.wall_pick(shown[at.saturating_sub(1)]),
            (None, 1, _) if at + 1 < n => self.wall_pick(shown[at + 1]),
            // down from the last full line lands on the short one under it
            (None, 0, 1) if n > 0 && at / cols < n.saturating_sub(1) / cols => self.wall_pick(shown[(at + cols).min(n - 1)]),
            _ => {}
        }
    }

    /// Page up/down on the wall by `rows` lines (handling `lately` at the top).
    pub fn wall_page(&mut self, rows: isize) {
        let (shown, at) = self.wall_list();
        let n = shown.len();
        let (cols, lately) = (self.wall_cols.max(1), self.lately());
        if rows > 0 {
            if n == 0 {
                return;
            }
            let target = match self.late {
                Some(i) => ((rows - 1) as usize * cols + i.min(cols - 1)).min(n - 1),
                None => (at + rows as usize * cols).min(n - 1),
            };
            self.wall_pick(shown[target]);
        } else if self.late.is_none() && n > 0 {
            let step = (-rows) as usize * cols;
            if at < step && lately > 0 {
                self.late = Some((at % cols).min(lately - 1));
            } else {
                self.wall_pick(shown[at.saturating_sub(step)]);
            }
        }
    }

    /// Jump to the top, middle, or bottom of the wall.
    pub fn wall_jump(&mut self, where_: isize) {
        let (shown, _) = self.wall_list();
        let n = shown.len();
        let lately = self.lately();
        if where_ < 0 {
            if lately > 0 {
                self.late = Some(0);
            } else if n > 0 {
                self.wall_pick(shown[0]);
            }
        } else if where_ > 0 {
            if n > 0 {
                self.wall_pick(shown[n - 1]);
            } else if lately > 0 {
                self.late = Some(lately - 1);
            }
        } else if n > 0 {
            self.wall_pick(shown[n / 2]);
        }
    }

    /// Open the tile the cursor's on.
    pub fn wall_open(&mut self) {
        if let Some(l) = self.late.and_then(|i| self.late_links().get(i).cloned()) {
            return self.open_recent(l);
        }
        let Some(at) = self.wall_selected() else { return };
        if self.podcasts {
            let l = self.shows[at].clone();
            self.open_podcast_row(l);
        } else {
            self.open_playlist(at);
        }
        self.focus = Focus::Tracks;
    }

    /// `P` on the wall: play the highlighted tile directly without switching away.
    pub fn wall_play(&mut self) {
        if let Some(l) = self.late.and_then(|i| self.late_links().get(i).cloned()) {
            self.flash(format!("playing {}", l.name));
            return self.play_uri(l.uri);
        }
        let Some(at) = self.wall_selected() else { return };
        if self.podcasts {
            let l = self.shows[at].clone();
            match l.uri.as_str() {
                CONTINUE_KEY => {
                    if !self.continuing.is_empty() {
                        let q = Queue::new(CONTINUE_KEY.into(), l.name, Arc::new(self.continuing.clone()));
                        self.play_queue(q, Some(0));
                    }
                }
                NEW_KEY => {
                    self.open_podcast_row(l);
                    self.play_from_view(Some(0));
                }
                _ => {
                    self.flash(format!("playing {}", l.name));
                    self.play_uri(l.uri);
                }
            }
        } else if let Some(pl) = self.playlists.get(at).cloned() {
            let cached = self.cached_list(&pl.key());
            if !cached.is_empty() {
                let sorted = self.sort.order(&cached);
                let q = Queue { sorted, ..Queue::new(pl.key(), pl.name.clone(), cached) };
                self.play_queue(q, None);
            } else {
                self.flash(format!("playing {}", pl.name));
                self.play_uri(pl.uri());
            }
        }
    }

    /// Highlighted wall item's Spotify URI, if it has one (for `y` copy link).
    pub fn wall_uri(&self) -> Option<String> {
        if let Some(l) = self.late.and_then(|i| self.late_links().get(i).cloned()) {
            return Some(l.uri);
        }
        let at = self.wall_selected()?;
        if self.podcasts {
            Some(self.shows[at].uri.clone())
        } else {
            Some(self.playlists[at].uri())
        }
    }

    /// Something played lately: a list opens; a song plays, there being nothing to open.
    fn open_recent(&mut self, l: Link) {
        match l.uri.split(':').nth(1) {
            Some("album") => {
                let by = l.sub.rsplit(" · ").next().unwrap_or_default().to_string();
                self.open_album(l.uri, l.name, By::named(by));
            }
            Some("artist") => self.open_artist(l.uri, l.name),
            Some("show") => self.open_show(l.uri, l.name, None),
            Some("track" | "episode") => self.play_uri(l.uri),
            _ => self.open_found_playlist(l.uri, l.name, l.image),
        }
    }
}

pub fn draw_wall(f: &mut Frame, app: &mut App, area: Rect, th: &Theme) {
    // covers as tall as lets two lines and a bit show, six or so to a line
    let rows = (area.height.saturating_sub(4) / 2).saturating_sub(LINE_GAP + NAME).clamp(3, 7);
    let cover_w = app.art.columns(rows);
    let tile_w = cover_w + 3;
    let cols = ((area.width + 3) / tile_w).max(1) as usize;
    app.wall_cols = cols;
    let recent = app.late_links();
    let lately = recent.len();
    let line_h = rows + LINE_GAP + NAME;
    let playing = app.queue.as_ref().map(|q| q.key.clone());

    let mut tiles: Vec<Vec<Tile>> = vec![];
    if lately > 0 {
        tiles.push(recent.iter().enumerate().map(|(i, l)| Tile { name: l.name.clone(), image: l.image.clone(), uri: l.uri.clone(), hot: Hot::Late(i) }).collect());
    }
    let indices = app.wall_indices();
    let mine: Vec<Tile> = if app.podcasts {
        indices.iter().map(|&i| { let l = &app.shows[i]; Tile { name: l.name.clone(), image: l.image.clone(), uri: l.uri.clone(), hot: Hot::Tile(i) } }).collect()
    } else {
        indices.iter().map(|&i| { let p = &app.playlists[i]; Tile { name: p.name.clone(), image: p.image.clone().filter(|_| p.id.is_some()), uri: p.key(), hot: Hot::Tile(i) } }).collect()
    };
    let mut mine = mine.into_iter().peekable();
    while mine.peek().is_some() {
        tiles.push(mine.by_ref().take(cols).collect());
    }
    if tiles.is_empty() {
        let msg = if app.wall_filtering() { "no matching playlists" } else { "your playlists show up here" };
        f.render_widget(Paragraph::new(Span::styled(msg, Style::new().fg(th.dim))), Rect { height: 1, ..area });
        return;
    }

    let picked = match app.late {
        Some(i) if lately > 0 => Hot::Late(i.min(lately - 1)),
        _ => Hot::Tile(app.wall_selected().unwrap_or(0)),
    };
    let line = tiles.iter().position(|l| l.iter().any(|t| t.hot == picked)).unwrap_or(0);
    // a heading takes a line of its own
    let headed = |n: usize| n == 0 || n == 1 && lately > 0;
    // and some air over the second, where there's room to spare
    let air = u16::from(area.height >= line_h * 2 + 3);
    let fits = |from: usize| {
        let mut left = area.height;
        (from..tiles.len()).take_while(|&n| {
            let h = line_h + u16::from(headed(n)) + if n == 1 && lately > 0 { air } else { 0 };
            let fits = left >= h;
            left = left.saturating_sub(h);
            fits
        }).count().max(1)
    };
    app.wall_off = app.wall_off.min(line);
    while line >= app.wall_off + fits(app.wall_off) {
        app.wall_off += 1;
    }
    // nothing left empty at the bottom that a line above would fill
    while app.wall_off > 0 && app.wall_off - 1 + fits(app.wall_off - 1) >= tiles.len() {
        app.wall_off -= 1;
    }
    let fits = fits(app.wall_off);

    let from = app.wall_off;
    let mut y = area.y;
    for (line_idx, tile_line) in tiles.iter().skip(from).take(fits).enumerate() {
        let abs_line = from + line_idx;
        let first_mine = abs_line == usize::from(lately > 0);
        let heading = match tile_line[0].hot {
            Hot::Late(_) => Some("lately"),
            _ if first_mine && app.podcasts => Some("podcasts"),
            _ if first_mine => Some("playlists"),
            _ => None,
        };
        if let Some(h) = heading {
            if first_mine && lately > 0 && y > area.y {
                y += air;
            }
            f.render_widget(Paragraph::new(Span::styled(h, Style::new().fg(th.accent2).bold())), Rect { y, height: 1, ..area });
            y += 1;
        }
        for (i, t) in tile_line.iter().enumerate() {
            let x = area.x + i as u16 * tile_w;
            let r = Rect { x, y: y + 1, width: cover_w, height: rows };
            let on = t.hot == picked;
            if on {
                frame_tile(f, r, th);
            }
            let heart = t.uri == "liked";
            if !app.art.draw(f, t.image.as_deref(), r.x, r.y, rows) {
                blank_cover(f, app, r, &t.name, heart, th);
            }
            let here = playing.as_deref().is_some_and(|k| k == t.uri || t.uri.strip_prefix("spotify:playlist:") == Some(k));
            let pinned = !app.podcasts && matches!(t.hot, Hot::Tile(_)) && app.pinned.iter().any(|id| id == &t.uri);
            let mark = match (here, pinned) {
                (true, _) => format!("{} ", dancer(app)),
                (false, true) => "★ ".into(),
                _ => String::new(),
            };
            let name = fit(&format!("{mark}{}", t.name), cover_w as usize + if on { 0 } else { 1 });
            let style = match (on, here, pinned) {
                (true, _, _) => Style::new().fg(on_accent(th)).bg(th.accent).bold(),
                (_, true, _) => Style::new().fg(th.accent).bold(),
                (_, _, true) => Style::new().fg(th.text),
                _ => Style::new().fg(th.sub),
            };
            let label = Rect { x, y: r.bottom(), width: cover_w + 1, height: 1 };
            if label.bottom() <= area.bottom() {
                if on {
                    f.render_widget(Paragraph::new(Span::styled(format!("{name:<w$}", w = cover_w as usize), style)), Rect { width: cover_w, ..label });
                } else {
                    f.render_widget(Paragraph::new(Span::styled(name, style)), label);
                }
            }
            app.hits.push((Rect { height: rows + 1, ..r }, t.hot));
        }
        y += line_h;
    }
    // more below or above
    if tiles.len() > fits && area.width > 0 {
        let more = tiles.len() - fits;
        let h = area.height as usize;
        let thumb = (h * fits / tiles.len()).max(1);
        let at = (h - thumb) * from / more;
        for dy in 0..thumb {
            f.buffer_mut()[(area.right(), area.y + (at + dy) as u16)].set_symbol("▐").set_fg(th.dim);
        }
    }
}

/// Text on the accent.
pub fn on_accent(th: &Theme) -> Color {
    let c = theme::rgb_hex(th.accent).map_or([0.0; 3], canvas::rgb);
    let [r, g, b] = chroma::on(c).map(|v| (v * 255.0) as u8);
    Color::Rgb(r, g, b)
}

/// A mat of the accent around the picked cover, half a cell wide.
fn frame_tile(f: &mut Frame, r: Rect, th: &Theme) {
    let st = Style::new().fg(th.accent);
    let buf = f.buffer_mut();
    let mut put = |x: i32, y: i32, s: &str| {
        if let Some(c) = (x >= 0 && y >= 0).then(|| buf.cell_mut((x as u16, y as u16))).flatten() {
            c.set_symbol(s).set_style(st);
        }
    };
    let (x0, y0, x1, y1) = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32);
    for x in x0..x1 {
        put(x, y0 - 1, "▄");
    }
    put(x0 - 1, y0 - 1, "▗");
    put(x1, y0 - 1, "▖");
    for y in y0..=y1 {
        put(x0 - 1, y, "▐");
        put(x1, y, "▌");
    }
}
