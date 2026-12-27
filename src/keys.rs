// Keyboard: reading keys from the terminal, and what each one does. Typing in the search and
// find prompts edits their text (set_search, set_find); the keys that aren't typing (enter, esc,
// tab, arrows) go to on_search_key / on_find_key, ctrl keys stay in on_press, the rest to on_key.

use crate::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Backspace,
}

/// A key from the terminal, and whether ctrl was held.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Press {
    pub key: Key,
    pub ctrl: bool,
}

/// The mouse, where it is in cells from the top left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mouse {
    pub act: MouseAct,
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MouseAct {
    Press,
    Drag, // moved with the button down
    Release,
    Up,   // the wheel
    Down,
}

const DETACHED: &str = "detached; `spot` brings it back";

impl App {
    /// A key from the terminal: the prompts' typing, keys only the TUI has, then on_key.
    pub fn on_press(&mut self, Press { key, ctrl }: Press) {
        // wherever you are: like closing the terminal, not like q
        if ctrl && key == Key::Char('c') {
            return self.detach_terminal_saying(DETACHED);
        }
        // ctrl+n / ctrl+p move as the arrows do, in the lists and every prompt
        let k = match key {
            Key::Char('n') if ctrl => Key::Down,
            Key::Char('p') if ctrl => Key::Up,
            k => k,
        };
        if self.picker.is_some() {
            return self.on_picker_key(Press { key: k, ctrl });
        }
        // the find and search prompts: typing edits their text, the rest goes to their keys
        let typing = self.find.clone().map(|t| (t, true)).or_else(|| self.input.clone().map(|t| (t, false)));
        if let Some((mut text, find)) = typing {
            match k {
                Key::Backspace => _ = text.pop(),
                Key::Char('u') if ctrl => text.clear(),
                Key::Char('w') if ctrl => pop_word(&mut text),
                Key::Char(c) if !ctrl => text.push(c),
                _ if find => return self.on_find_key(k),
                _ => return self.on_search_key(k),
            }
            return if find { self.set_find(&text) } else { self.set_search(&text) };
        }
        if self.help {
            // any key closes the key help
            self.help = false;
            return;
        }
        self.status.clear();
        if !ctrl && self.on_stage_key(k) {
            return;
        }
        match k {
            Key::Char('t') if ctrl => self.flash(format!("theme: {}", cycle_family())),
            Key::Char('f') if ctrl => {
                if self.focus == Focus::Tracks && self.view.info.is_some() {
                    self.flash("ctrl+f filters lists and the wall (press v on artist pages)");
                } else {
                    self.set_find("");
                }
            }
            Key::Char('d') if ctrl => self.page_move(1),
            Key::Char('u') if ctrl => self.page_move(-1),
            _ if ctrl => {}
            _ => self.off_the_wall(|app| app.on_key(k)),
        }
    }

    /// Do something that may open a list. The wall is home: esc from what's opened off it comes
    /// back to it, not to whatever was open before.
    fn off_the_wall(&mut self, act: impl FnOnce(&mut App)) {
        let (wall, view) = (self.focus == Focus::Playlists, self.view.id);
        act(self);
        if wall && self.focus == Focus::Tracks && self.view.id != view {
            self.history.clear();
        }
    }

    /// A search is settled on (enter, tab): it stays open, and from the wall esc goes back there.
    fn settle_search(&mut self) {
        self.input = None;
        self.live_search = false;
        self.focus = Focus::Tracks;
        if std::mem::take(&mut self.from_wall) {
            self.history.clear();
        }
    }

    /// The find field's text changed.
    pub fn set_find(&mut self, text: &str) {
        self.find = Some(text.to_string());
        if self.focus == Focus::Playlists {
            if !text.trim().is_empty() {
                self.late = None;
            }
            let first = self.wall_indices().first().copied();
            if self.podcasts {
                self.sh_state.select(first);
            } else {
                self.pl_state.select(first);
            }
        } else {
            self.refilter();
            self.tr_state.select(Some(0));
        }
    }

    /// The find field's keys that aren't typing.
    pub fn on_find_key(&mut self, k: Key) {
        if self.focus == Focus::Playlists {
            match k {
                Key::Esc => self.close_find(),
                Key::Enter => {
                    let chosen = self.wall_selected();
                    self.close_find();
                    if let Some(i) = chosen {
                        self.wall_pick(i);
                        self.off_the_wall(App::wall_open);
                    }
                }
                Key::Left => self.wall_move(-1, 0),
                Key::Right => self.wall_move(1, 0),
                Key::Up => self.wall_move(0, -1),
                Key::Down => self.wall_move(0, 1),
                Key::PageDown => self.page_move(1),
                Key::PageUp => self.page_move(-1),
                _ => {}
            }
            return;
        }
        match k {
            Key::Esc => self.close_find(),
            Key::Enter => {
                // play the match, but queue the whole list so playback continues through the playlist
                if let Some(i) = self.selected_track() {
                    self.close_find();
                    self.activate(i);
                }
            }
            Key::Down => self.move_sel(1),
            Key::Up => self.move_sel(-1),
            Key::PageDown => self.page_move(1),
            Key::PageUp => self.page_move(-1),
            _ => {}
        }
    }

    /// The search field's text changed: results come as you type.
    pub fn set_search(&mut self, text: &str) {
        if self.input.as_deref() == Some(text) {
            return;
        }
        self.input = Some(text.to_string());
        self.search_soon();
    }

    /// The search field's keys that aren't typing: enter plays the top result, tab goes into the
    /// results, esc goes back to what was open.
    pub fn on_search_key(&mut self, k: Key) {
        match k {
            Key::Enter => {
                let typed = self.input.as_deref().is_some_and(|q| !q.trim().is_empty());
                self.search_at = None;
                self.run_search();
                self.settle_search();
                // enter plays what the cursor's on (the top result, unless it was moved), now or
                // once the results are in
                if typed && self.view.search_query().is_some() {
                    self.act_on_load = Some(self.view.id);
                    if !self.view.loading {
                        self.act_on_found();
                    }
                }
            }
            Key::Esc => {
                self.input = None;
                self.search_at = None;
                self.end_live_search();
                if std::mem::take(&mut self.from_wall) {
                    self.focus = Focus::Playlists;
                }
            }
            // into the results, playing nothing: the cursor's theirs from here (tab again goes
            // on through a page's sections)
            Key::Tab => {
                self.search_at = None;
                self.run_search();
                self.settle_search();
            }
            // the results' cursor: by line on a page of cards, else by row
            Key::Up if self.live_search => {
                if self.grid_move(0, -1).is_none() {
                    self.move_sel(-1);
                }
            }
            Key::Down if self.live_search => {
                if self.grid_move(0, 1).is_none() {
                    self.move_sel(1);
                }
            }
            Key::PageDown if self.live_search => self.page_move(1),
            Key::PageUp if self.live_search => self.page_move(-1),
            _ => {}
        }
    }

    /// Enter on a search: play the highlighted song, or the album from its first (opened too,
    /// and played once its songs are in); an artist is only opened. A search for only albums,
    /// artists or podcasts just lists them.
    pub fn act_on_found(&mut self) {
        self.act_on_load = None;
        if self.view.kind != Kind::Tracks {
            return;
        }
        let Some(i) = self.selected_track() else { return };
        let from = self.view.id;
        self.activate(i);
        if self.view.id != from && self.view.key.starts_with("spotify:album:") {
            if self.view.tracks.is_empty() {
                self.act_on_load = Some(self.view.id);
            } else {
                self.activate(0);
            }
        }
    }

    /// A click does what's under it (a row is picked first, then played); a drag along the
    /// waveform scrubs; the wheel moves the cursor.
    pub fn on_mouse(&mut self, m: Mouse) {
        if self.picker.is_some() {
            return;
        }
        if self.help {
            self.help = m.act != MouseAct::Press;
            return;
        }
        let at = ratatui::layout::Position { x: m.x, y: m.y };
        let hot = self.hits.iter().rev().find(|(r, _)| r.contains(at)).map(|h| h.1);
        match (m.act, hot) {
            (MouseAct::Up | MouseAct::Down, _) if self.light.stage.is_some() => {}
            (MouseAct::Up | MouseAct::Down, _) => {
                let d = if m.act == MouseAct::Up { -1 } else { 1 };
                if self.focus == Focus::Playlists {
                    self.wall_move(0, d);
                } else if self.grid_move(0, d).is_none() {
                    // stops at the ends, where a key would go around
                    let (n, at) = (self.shown().len(), self.tr_state.selected().unwrap_or(0));
                    self.tr_state.select(Some(at.saturating_add_signed(d * 3).min(n.saturating_sub(1))));
                }
            }
            // the playhead follows a drag, wherever the mouse strays, and the song goes there once
            // it's let go: seeking on every step would ask Spotify for a piece of each
            (MouseAct::Press, Some(Hot::Seek(..))) => self.light.scrub = self.scrub_at(m.x),
            (MouseAct::Drag, _) if self.light.scrub.is_some() => self.light.scrub = self.scrub_at(m.x),
            (MouseAct::Release, _) => {
                if let Some(ms) = self.light.scrub.take() {
                    self.seek_to(ms);
                }
            }
            (MouseAct::Press, Some(hot)) => match hot {
                Hot::Late(i) => {
                    self.late = Some(i);
                    self.off_the_wall(App::wall_open);
                }
                Hot::Tile(i) => {
                    self.wall_pick(i);
                    self.off_the_wall(App::wall_open);
                }
                Hot::Row(r) if self.tr_state.selected() == Some(r) => self.enter(),
                Hot::Row(r) => self.tr_state.select(Some(r)),
                Hot::Toggle => self.toggle(),
                Hot::Stage => self.toggle_stage(),
                Hot::Shuffle => self.toggle_shuffle(),
                Hot::Repeat => self.cycle_repeat(),
                Hot::Back => self.on_key(Key::Esc),
                Hot::Seek(..) => {}
            },
            _ => {}
        }
    }

    /// The time in the song at column `x` of the waveform.
    fn scrub_at(&self, x: u16) -> Option<u64> {
        let (left, w) = self.hits.iter().find_map(|h| if let Hot::Seek(x, w) = h.1 { Some((x, w)) } else { None })?;
        let ms = self.now()?.ms;
        Some(ms * x.saturating_sub(left).min(w) as u64 / w.max(1) as u64)
    }

    /// A key while no prompt has the keyboard.
    pub fn on_key(&mut self, k: Key) {
        match k {
            Key::Char('q') => self.quit = true,
            Key::Char('d') => self.detach_terminal_saying(DETACHED),
            Key::Char('/') => {
                self.from_wall = self.focus == Focus::Playlists;
                self.input = Some(String::new());
            }
            Key::Char('z') => self.toggle_stage(),
            Key::Char('w') => self.toggle_words(),
            Key::Char('?') => self.help = true,
            Key::Char('[') => self.back(),
            Key::Char(']') => self.forward(),
            // the wall: tile to tile, line to line
            Key::Left | Key::Char('h') if self.focus == Focus::Playlists => self.wall_move(-1, 0),
            Key::Right | Key::Char('l') if self.focus == Focus::Playlists => self.wall_move(1, 0),
            Key::Up | Key::Char('k') if self.focus == Focus::Playlists => self.wall_move(0, -1),
            Key::Down | Key::Char('j') if self.focus == Focus::Playlists => self.wall_move(0, 1),
            Key::Esc | Key::Backspace if self.focus == Focus::Playlists => {}
            Key::Char('P') if self.focus == Focus::Playlists => self.wall_play(),
            Key::Char('*') if self.focus == Focus::Playlists && self.late.is_none() && !self.podcasts => {
                if let Some(i) = self.pl_state.selected() {
                    self.toggle_pin(i);
                }
            }
            // `v`: how the open list is shown; a playlist's order, an artist page's part
            Key::Char('v') if self.dated() => self.set_sort(self.sort.next()),
            Key::Char('v') => self.toggle_artist_mode(),
            // cards: left and right go card to card, up and down line to line (stops at column 0)
            Key::Left | Key::Char('h') if self.focus == Focus::Tracks && self.grid_move(-1, 0).is_some() => {}
            Key::Right | Key::Char('l') if self.focus == Focus::Tracks && self.grid_move(1, 0).is_some() => {}
            Key::Down | Key::Char('j') if self.focus == Focus::Tracks && self.grid_move(0, 1).is_some() => {}
            Key::Up | Key::Char('k') if self.focus == Focus::Tracks && self.grid_move(0, -1).is_some() => {}
            // a search's page or an artist's: tab goes section to section
            Key::Tab | Key::BackTab if self.focus == Focus::Tracks && self.view.info.is_some() && self.section_jump(k == Key::BackTab) => {}
            Key::Char('P') if self.view.artist.is_some() && self.view.info.is_some() => self.play_artist(),
            // tab toggles between the wall and an already-open list (never an empty placeholder)
            Key::Tab | Key::BackTab => {
                self.focus = match self.focus {
                    Focus::Playlists if !self.view.key.is_empty() => Focus::Tracks,
                    Focus::Tracks => Focus::Playlists,
                    _ => Focus::Playlists,
                };
            }
            Key::Char(' ') => self.toggle(),
            Key::Char('s') => self.toggle_shuffle(),
            Key::Char('r') => self.cycle_repeat(),
            Key::Char('P') => self.play_from_view(None),
            Key::Char('a') => self.goto_album(),
            Key::Char('A') => self.goto_artist(),
            Key::Char('R') => self.goto_radio(),
            Key::Char('y') => self.copy_link(),
            Key::Char('m') => self.toggle_podcasts(),
            Key::Char('f') => self.cycle_releases(),
            // back through what was open, and from the first of those to the wall
            Key::Esc | Key::Backspace => self.back(),
            Key::Char('n') => self.skip_soon(1),
            Key::Char('p') => self.prev(),
            Key::Char('.') => self.seek_by(10_000),
            Key::Char(',') => self.seek_by(-10_000),
            Key::Char('+') | Key::Char('=') => self.set_volume(3277),
            Key::Char('-') => self.set_volume(-3277),
            Key::Char('o') => self.show_queue(),
            Key::Char('e') => self.enqueue_selected(),
            Key::Char('Q') => self.open_queue(),
            Key::Char('x') => self.dequeue_selected(),
            Key::Char('L') => self.toggle_like(),
            Key::Char('t') => self.open_picker(),
            Key::Enter => self.enter(),
            Key::Down | Key::Char('j') => self.move_sel(1),
            Key::Up | Key::Char('k') => self.move_sel(-1),
            Key::PageDown => self.page_move(1),
            Key::PageUp => self.page_move(-1),
            Key::Char('g') | Key::Home => self.jump_end(false),
            Key::Char('G') | Key::End => self.jump_end(true),
            Key::Char('M') => self.move_to_middle(),
            _ => {}
        }
    }

    /// Enter: open the wall's tile, or play / open the row.
    pub fn enter(&mut self) {
        match self.focus {
            Focus::Playlists => self.wall_open(),
            Focus::Tracks => {
                if let Some(i) = self.selected_track() {
                    self.activate(i);
                }
            }
        }
    }
}

/// Remove trailing whitespace and the last word from a prompt buffer (`ctrl+w`).
pub fn pop_word(s: &mut String) {
    while s.ends_with(char::is_whitespace) {
        s.pop();
    }
    while let Some(c) = s.chars().next_back() {
        if c.is_whitespace() {
            break;
        }
        s.pop();
    }
}

/// An SGR mouse report's `button;x;y` (from 1). Only the left button and the wheel do anything.
fn mouse(params: &[u8], down: bool) -> Option<Mouse> {
    let mut n = std::str::from_utf8(params).ok()?.split(';').map(|p| p.parse::<u16>().ok());
    let (button, x, y) = (n.next()??, n.next()??, n.next()??);
    // 4, 8 and 16 are shift, alt and ctrl
    let act = match button & !28 {
        0 if down => MouseAct::Press,
        0 => MouseAct::Release,
        32 => MouseAct::Drag,
        64 => MouseAct::Up,
        65 => MouseAct::Down,
        _ => return None,
    };
    Some(Mouse { act, x: x.saturating_sub(1), y: y.saturating_sub(1) })
}

/// Parse raw terminal input. Crossterm's reader can't be used: it treats the terminal's color
/// scheme report (`CSI ? 997 ; 1|2 n`) as an unfinished sequence and swallows the keys after it.
pub fn parse_input(b: &[u8]) -> Vec<Msg> {
    let key = |key| Msg::Key(Press { key, ctrl: false });
    let ctrl = |c: u8| Msg::Key(Press { key: Key::Char(c as char), ctrl: true });
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            // a lone ESC at the end of a read is the Esc key; otherwise it starts a sequence
            0x1b if i + 1 == b.len() => {
                out.push(key(Key::Esc));
                i += 1;
            }
            0x1b => match b[i + 1] {
                b'[' => {
                    let start = i + 2;
                    let Some(len) = b[start..].iter().position(|c| (0x40..=0x7e).contains(c)) else { break };
                    let (params, fin) = (&b[start..start + len], b[start + len]);
                    i = start + len + 1;
                    let first = params.split(|&c| c == b';').next().unwrap_or(b"");
                    out.extend(match (fin, first) {
                        (b'A', _) => Some(key(Key::Up)),
                        (b'B', _) => Some(key(Key::Down)),
                        (b'C', _) => Some(key(Key::Right)),
                        (b'D', _) => Some(key(Key::Left)),
                        (b'H', _) | (b'~', b"1" | b"7") => Some(key(Key::Home)),
                        (b'F', _) | (b'~', b"4" | b"8") => Some(key(Key::End)),
                        (b'~', b"5") => Some(key(Key::PageUp)),
                        (b'~', b"6") => Some(key(Key::PageDown)),
                        (b'Z', _) => Some(key(Key::BackTab)),
                        (b'I', _) => Some(Msg::Focused(true)),
                        (b'O', _) => Some(Msg::Focused(false)),
                        (b'M' | b'm', _) if params.starts_with(b"<") => mouse(&params[1..], fin == b'M').map(Msg::Mouse),
                        (b'n', _) if params == b"?997;1" || params == b"?997;2" => {
                            Some(Msg::Scheme(params == b"?997;2"))
                        }
                        _ => None,
                    });
                }
                b'O' if i + 2 < b.len() => {
                    out.extend(match b[i + 2] {
                        b'A' => Some(key(Key::Up)),
                        b'B' => Some(key(Key::Down)),
                        b'C' => Some(key(Key::Right)),
                        b'D' => Some(key(Key::Left)),
                        b'H' => Some(key(Key::Home)),
                        b'F' => Some(key(Key::End)),
                        _ => None,
                    });
                    i += 3;
                }
                // OSC: the background color we ask for when the scheme changes; skip anything else
                b']' => {
                    i += 2;
                    let start = i;
                    while i < b.len() && b[i] != 0x07 && !(b[i] == 0x1b && b.get(i + 1) == Some(&b'\\')) {
                        i += 1;
                    }
                    out.extend(parse_bg_reply(&b[start..i]).map(Msg::Background));
                    i += if b.get(i) == Some(&0x1b) { 2 } else { 1 };
                }
                // Alt+key: unused, drop both bytes
                _ => i += 2,
            },
            b'\r' | b'\n' => {
                out.push(key(Key::Enter));
                i += 1;
            }
            b'\t' => {
                out.push(key(Key::Tab));
                i += 1;
            }
            0x7f | 0x08 => {
                out.push(key(Key::Backspace));
                i += 1;
            }
            c @ 0x01..=0x1a => {
                out.push(ctrl(b'a' + c - 1));
                i += 1;
            }
            c if c < 0x20 => i += 1,
            c => {
                let len = match c {
                    0xf0.. => 4,
                    0xe0.. => 3,
                    0xc0.. => 2,
                    _ => 1,
                };
                if let Some(ch) = b.get(i..i + len).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| s.chars().next()) {
                    out.push(key(Key::Char(ch)));
                }
                i += len;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(b: &[u8]) -> Vec<(Key, bool)> {
        parse_input(b).into_iter().filter_map(|m| match m {
            Msg::Key(p) => Some((p.key, p.ctrl)),
            _ => None,
        }).collect()
    }

    #[test]
    fn reads_keys_arrows_and_ctrl() {
        assert_eq!(keys(b"j\x1b[A\x06\r\t\x7f"), [(Key::Char('j'), false), (Key::Up, false), (Key::Char('f'), true), (Key::Enter, false), (Key::Tab, false), (Key::Backspace, false)]);
        assert_eq!(keys(b"\x1b"), [(Key::Esc, false)]);
        assert_eq!(keys("é".as_bytes()), [(Key::Char('é'), false)]);
    }

    #[test]
    fn reads_the_mouse_and_focus() {
        let m = parse_input(b"\x1b[<0;10;5M\x1b[<0;10;5m\x1b[<65;1;1M\x1b[Oj\x1b[I");
        assert!(matches!(m[0], Msg::Mouse(Mouse { act: MouseAct::Press, x: 9, y: 4 })));
        assert!(matches!(m[1], Msg::Mouse(Mouse { act: MouseAct::Release, x: 9, y: 4 })));
        assert!(matches!(m[2], Msg::Mouse(Mouse { act: MouseAct::Down, x: 0, y: 0 })));
        assert!(matches!(m[3], Msg::Focused(false)));
        assert!(matches!(m[4], Msg::Key(Press { key: Key::Char('j'), .. })));
        assert!(matches!(m[5], Msg::Focused(true)));
        assert_eq!(m.len(), 6);
    }

    #[test]
    fn color_scheme_reports_dont_eat_keys() {
        let m = parse_input(b"\x1b[?997;2nq");
        assert!(matches!(m[0], Msg::Scheme(true)));
        assert!(matches!(m[1], Msg::Key(Press { key: Key::Char('q'), ctrl: false })));
    }

    #[test]
    fn pop_word_trims_last_word() {
        let mut s = "daft punk   ".to_string();
        pop_word(&mut s);
        assert_eq!(s, "daft ");
        pop_word(&mut s);
        assert_eq!(s, "");
        pop_word(&mut s);
        assert_eq!(s, "");
    }
}
