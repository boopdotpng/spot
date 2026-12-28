// What the right pane shows: opening lists, albums and artists, going back, the cursor and ctrl+f.

use crate::*;

/// How long typing has to stop for before searching.
const SEARCH_SETTLE: Duration = Duration::from_millis(140);

fn search_key(q: &str) -> String {
    format!("search:all:{q}")
}

/// Songs a search of everything lists under its top result.
const FOUND_SONGS: usize = 10;

/// A search's top result as a card whose line says what it is: "Artist",
/// "Album · whose · 2020", "Song · whose".
fn found_hit(kind: &str, i: &Value) -> Option<Hit> {
    let first = &i["artists"][0];
    let artist = |a: &Value| Some((a["uri"].as_str()?.to_string(), a["name"].as_str()?.to_string()));
    if kind == "track" {
        let t = parse_track(i)?;
        return Some(Hit { link: song_link(&t), song: Some(t), by: artist(first) });
    }
    let mut link = parse_link(kind, i)?;
    let (what, by) = match kind {
        "artist" => ("Artist", artist(i)),
        _ => {
            let what = match i["album_type"].as_str() {
                Some("single") => "Single",
                Some("compilation") => "Compilation",
                _ => "Album",
            };
            // parse_link's line ends "2020 album": the kind leads here instead
            if let Some((rest, _)) = link.sub.rsplit_once(' ') {
                link.sub = rest.trim_end().trim_end_matches(" ·").to_string();
            }
            (what, artist(first))
        }
    };
    link.sub = if link.sub.is_empty() { what.into() } else { format!("{what} · {}", link.sub) };
    Some(Hit { link, song: None, by })
}

/// What a search of everything shows: the top result, songs, artists, albums, playlists and
/// podcasts (as many as Spotify gives one request).
fn found(q: &str, v: &Value) -> (Option<Hit>, ArtistInfo) {
    let m = mixed(q, v);
    let hit = m.top.and_then(|(kind, i)| found_hit(kind, i));
    let links = |ty: &str, l: Vec<&Value>| l.into_iter().filter_map(|i| parse_link(ty, i)).collect();
    let info = ArtistInfo {
        top: m.tracks.into_iter().filter_map(parse_track).take(FOUND_SONGS).collect(),
        releases: links("album", m.albums),
        related: links("artist", m.artists),
        playlists: links("playlist", m.playlists),
        shows: links("show", m.shows),
        ..Default::default()
    };
    (hit, info)
}

impl App {
    pub fn new_view(&mut self, key: String, title: String, kind: Kind) -> View {
        self.view_seq += 1;
        View::new(self.view_seq, key, title, kind)
    }

    /// Put `v` in the right pane. `back` keeps the current view for esc to return to.
    pub fn show(&mut self, v: View, back: bool) {
        let sel = self.selected_track().unwrap_or(0);
        self.find = None;
        let old = std::mem::replace(&mut self.view, v);
        if back && !old.key.is_empty() {
            self.history.push((old, sel));
            if self.history.len() > 50 {
                self.history.remove(0);
            }
            // going somewhere new leaves nothing to go forward to, as in a browser
            self.ahead.clear();
        }
        self.refilter();
        self.tr_state = Sel::with(0);
    }

    pub fn back(&mut self) {
        if self.focus == Focus::Playlists {
            return;
        }
        if self.history.is_empty() {
            if !self.view.key.is_empty() {
                let sel = self.selected_track().unwrap_or(0);
                let old = std::mem::replace(&mut self.view, View { loading: false, ..View::new(0, String::new(), "Tracks".into(), Kind::Tracks) });
                self.ahead.push((old, sel));
            }
            self.find = None;
            self.focus = Focus::Playlists;
            return;
        }
        self.step(false);
    }

    /// Forward again, to the view `back` left (`]`).
    pub fn forward(&mut self) {
        self.step(true);
    }

    /// Back through the history, or forward through what `back` left; the view left goes on
    /// the other one.
    fn step(&mut self, forward: bool) {
        let here = self.selected_track().unwrap_or(0);
        let (from, to) = if forward { (&mut self.ahead, &mut self.history) } else { (&mut self.history, &mut self.ahead) };
        let Some((v, sel)) = from.pop() else { return };
        let old = std::mem::replace(&mut self.view, v);
        if !old.key.is_empty() {
            to.push((old, here));
        }
        self.returned_to(sel);
    }

    /// A view from the history is open again: its cursor back on the song it was on.
    fn returned_to(&mut self, sel: usize) {
        self.find = None;
        self.refilter();
        self.tr_state = Sel::with(self.row_of(sel).unwrap_or(0));
        self.focus = Focus::Tracks;
    }

    /// The view a message is for: the open one, or one waiting in the history (still loading).
    pub fn view_mut(&mut self, id: u64) -> Option<&mut View> {
        if self.view.id == id {
            return Some(&mut self.view);
        }
        self.history.iter_mut().chain(self.ahead.iter_mut()).map(|(v, _)| v).find(|v| v.id == id)
    }

    pub fn session(&self) -> Option<Session> {
        self.sess.borrow().clone()
    }

    /// The list with view key `key` as last seen: the playing queue's copy, else the disk cache's.
    pub fn cached_list(&self, key: &str) -> Arc<Vec<Track>> {
        match &self.queue {
            Some(q) if q.key == key => q.tracks.clone(),
            _ => Arc::new(read_tracks(&tracks_path(&list_key(key)))),
        }
    }

    /// Show `v` with `cached` at once, refreshed from `uri` in the background.
    fn show_list(&mut self, mut v: View, uri: String, cached: Arc<Vec<Track>>) {
        v.tracks = cached.clone();
        v.loading = cached.is_empty();
        if uri.starts_with("spotify:album:") {
            v.about = read_about(&uri);
            // whose it is, as the album credits it, over whatever opened it guessed
            if let Some(by) = By::album(read_album_by(&uri)) {
                v.by = Some(by);
            }
        }
        self.rt.spawn(load_list(self.api.clone(), self.sess.subscribe(), self.tx.clone(), v.id, uri, cached));
        self.show(v, true);
    }

    /// A playlist a search found: one of theirs as from the sidebar, anyone else's by its uri.
    pub fn open_found_playlist(&mut self, uri: String, name: String, cover: Option<String>) {
        if let Some(i) = self.playlists.iter().position(|p| p.uri() == uri) {
            self.open_playlist(i);
        } else {
            let key = uri.strip_prefix("spotify:playlist:").unwrap_or(&uri).to_string();
            let cached = self.cached_list(&key);
            let mut v = self.new_view(key, name, Kind::Tracks);
            v.cover = cover;
            self.show_list(v, uri, cached);
        }
        self.focus = Focus::Tracks;
    }

    /// Opens instantly from the disk cache (or the playing queue), then refreshes in the background.
    pub fn open_playlist(&mut self, i: usize) {
        let Some(pl) = self.playlists.get(i).cloned() else { return };
        let cached = self.cached_list(&pl.key());
        let v = self.new_view(pl.key(), pl.name.clone(), Kind::Tracks);
        self.show_list(v, pl.uri(), cached);
    }

    /// A show's episodes, newest first; `want` is an episode to land on.
    pub fn open_show(&mut self, uri: String, name: String, want: Option<String>) {
        let mut v = self.new_view(uri.clone(), name, Kind::Tracks);
        v.want = want;
        let cached = self.cached_list(&uri);
        self.show_list(v, uri, cached);
        self.focus = Focus::Tracks;
    }

    /// Enter on the podcast sidebar: a pinned list, or a followed show.
    pub fn open_podcast_row(&mut self, l: Link) {
        match l.uri.as_str() {
            CONTINUE_KEY => self.open_continuing(l.name),
            NEW_KEY => self.open_new_episodes(l.name),
            _ => self.open_show(l.uri, l.name, None),
        }
    }

    /// Show songs already at hand (nothing to fetch), with the keyboard on them.
    pub fn show_ready(&mut self, key: String, title: String, tracks: Arc<Vec<Track>>, back: bool) {
        let mut v = self.new_view(key, title, Kind::Tracks);
        v.tracks = tracks;
        v.loading = false;
        self.show(v, back);
        self.focus = Focus::Tracks;
    }

    /// `Continue listening`: episodes part way through, last played first.
    fn open_continuing(&mut self, title: String) {
        self.show_ready(CONTINUE_KEY.into(), title, Arc::new(self.continuing.clone()), true);
    }

    /// `New episodes`: instantly from the cache, less what's been heard since, then refreshed.
    fn open_new_episodes(&mut self, title: String) {
        let mut v = self.new_view(NEW_KEY.into(), title, Kind::Tracks);
        let heard: HashSet<String> = self.progress.iter().filter(|(_, ms)| **ms == HEARD).map(|(u, _)| u.clone()).collect();
        let mut cached = read_tracks(&tracks_path("new_episodes"));
        cached.retain(|t| !heard.contains(&t.uri));
        v.tracks = Arc::new(cached);
        v.loading = v.tracks.is_empty();
        let shows: Vec<Link> = self.shows.iter().filter(|s| is_show(&s.uri)).cloned().collect();
        self.rt.spawn(load_new_episodes(self.api.clone(), shows, heard, self.tx.clone(), v.id, v.tracks.clone()));
        self.show(v, true);
        self.focus = Focus::Tracks;
    }

    /// `m`: the sidebar lists podcasts instead of playlists, or back.
    pub fn toggle_podcasts(&mut self) {
        self.podcasts = !self.podcasts;
        self.focus = Focus::Playlists;
    }

    /// Search for what's in the prompt, unless those are already the results on show.
    pub fn run_search(&mut self) {
        let Some(q) = self.input.as_deref().map(str::trim).map(String::from) else { return };
        if q.is_empty() {
            return self.end_live_search();
        }
        if !(self.live_search && self.view.key == search_key(&q)) {
            self.open_search(q, !self.live_search);
            self.live_search = true;
        }
    }

    /// Search once typing has stopped for a moment.
    pub fn search_soon(&mut self) {
        self.search_at = Some(Instant::now() + SEARCH_SETTLE);
    }

    /// Back to what was open before the prompt's results.
    pub fn end_live_search(&mut self) {
        if let Some(task) = self.search_task.take() {
            task.abort();
        }
        if std::mem::take(&mut self.live_search) {
            self.back();
        }
    }

    /// `back` keeps the current view for esc; otherwise the results replace it. A search still
    /// paging is stopped: each page is a request, and nobody's waiting for those results now.
    pub fn open_search(&mut self, q: String, back: bool) {
        if let Some(task) = self.search_task.take() {
            task.abort();
        }
        let mut v = self.new_view(search_key(&q), format!("Search: {q}"), Kind::Tracks);
        v.info = Some(Arc::default());
        let (api, tx, view) = (self.api.clone(), self.tx.clone(), v.id);
        let task = self.rt.spawn(async move {
            let _ = tx.send(match search_all(&api, &q, 10).await {
                Ok(v) => Msg::Found { view, found: Box::new(found(&q, &v)) },
                Err(error) => Msg::Failed { view, error },
            });
        });
        self.search_task = Some(task.abort_handle());
        self.show(v, back);
        self.focus = Focus::Tracks;
    }

    /// An album, titled by its name; `by` shows under it (the artist goes to their page).
    pub fn open_album(&mut self, uri: String, name: String, mut by: By) {
        // always at the top, even when it was opened from one of its songs
        let mut v = self.new_view(uri.clone(), name, Kind::Tracks);
        let cached = Arc::new(read_tracks(&tracks_path(&uri_key(&uri))));
        by.find_artist(&cached);
        v.by = Some(by);
        self.show_list(v, uri, cached);
        self.focus = Focus::Tracks;
    }

    /// Open an album or artist from a search result or an artist's releases.
    pub fn open_link(&mut self, i: usize) {
        let Some(l) = self.view.links.get(i).cloned() else { return };
        match self.view.kind {
            Kind::Artists => return self.open_artist(l.uri, l.name),
            Kind::Shows => return self.open_show(l.uri, l.name, None),
            _ => {}
        }
        let by = self.release_by(&l);
        self.open_album(l.uri, l.name, by);
    }

    /// Whose a listed release is: an artist's releases are theirs; a search result's line
    /// starts with whose it is.
    pub fn release_by(&self, l: &Link) -> By {
        match &self.view.artist {
            Some(name) => By::one(self.view.key.clone(), name.clone()),
            None => By::named(l.sub.split(" · ").next().unwrap_or_default().to_string()),
        }
    }

    /// What goto album/artist/like/picker acts on: the highlighted song (including a search's top
    /// result song), else the one playing.
    pub fn target_track(&self) -> Option<Track> {
        if self.focus == Focus::Tracks && self.view.kind == Kind::Tracks {
            if let Some(i) = self.selected_track() {
                if let Some(t) = self.view.tracks.get(i) {
                    return Some(t.clone());
                }
                if self.view.info.is_some()
                    && let Some((Section::Top, _)) = self.card_at(i)
                    && let Some(t) = self.view.hit.as_ref().and_then(|h| h.song.as_ref())
                {
                    return Some(t.clone());
                }
            }
        }
        self.now().cloned()
    }

    /// Highlighted card on an overview page, if the cursor is on one (not on a song row).
    fn selected_card(&self) -> Option<(Section, Link)> {
        if self.focus != Focus::Tracks || self.view.info.is_none() {
            return None;
        }
        let i = self.selected_track()?;
        (i >= self.view.tracks.len()).then(|| self.card_at(i)).flatten()
    }

    pub fn goto_album(&mut self) {
        if let Some((s, l)) = self.selected_card() {
            if l.uri.starts_with("spotify:album:") {
                let by = self.release_by(&l);
                return self.open_album(l.uri, l.name, by);
            }
            if s != Section::Top || self.view.hit.as_ref().and_then(|h| h.song.as_ref()).is_none() {
                return self.flash("not a song or album");
            }
        }
        let Some(t) = self.target_track() else { return };
        if t.is_episode() {
            return self.goto_show(t);
        }
        let Some(uri) = id_uri("album", t.album_id) else { return };
        self.open_album(uri, t.album.clone(), By::lead(&t));
    }

    pub fn goto_artist(&mut self) {
        if let Some((s, l)) = self.selected_card() {
            if l.uri.starts_with("spotify:artist:") {
                return self.open_artist(l.uri, l.name);
            }
            if s != Section::Top || self.view.hit.as_ref().and_then(|h| h.song.as_ref()).is_none() {
                return self.flash("not a song or artist");
            }
        }
        let Some(t) = self.target_track() else { return };
        if t.is_episode() {
            return self.goto_show(t);
        }
        let Some(uri) = id_uri("artist", t.artist_id) else { return };
        self.open_artist(uri, t.artists[..t.lead].to_string());
    }

    /// `R`: the highlighted song's radio (or the playing one's, from the sidebar).
    pub fn goto_radio(&mut self) {
        if let Some((s, _)) = self.selected_card()
            && (s != Section::Top || self.view.hit.as_ref().and_then(|h| h.song.as_ref()).is_none())
        {
            return self.flash("R starts radio for a song");
        }
        let Some(t) = self.target_track() else { return };
        if t.is_episode() {
            return self.flash("episodes have no radio");
        }
        self.flash("finding its radio…");
        let (sess, tx) = (self.sess.subscribe(), self.tx.clone());
        self.rt.spawn(async move {
            let station = match ready(sess).await {
                Ok(s) => radio_station(&s, &t.uri).await,
                Err(e) => Err(e),
            };
            let _ = tx.send(match station {
                Ok((uri, name, p)) => Msg::Open { uri, name, cover: playlist_cover(&p).or_else(|| t.cover.clone()) },
                Err(e) => Msg::Status(e),
            });
        });
    }

    /// `y`: the highlighted item's link (card, wall item, song, or playing song) onto the
    /// clipboard, or shown when there's no clipboard to put it on (over ssh).
    pub fn copy_link(&mut self) {
        let uri = if self.focus == Focus::Playlists {
            self.wall_uri().filter(|u| u.starts_with("spotify:")).or_else(|| self.now().map(|t| t.uri.clone()))
        } else if let Some((_, l)) = self.selected_card() {
            Some(l.uri)
        } else if self.view.kind != Kind::Tracks {
            self.selected_track().and_then(|i| self.view.links.get(i)).map(|l| l.uri.clone())
        } else {
            self.target_track().map(|t| t.uri)
        };
        let Some(uri) = uri else { return };
        let Some((kind, id)) = uri.strip_prefix("spotify:").and_then(|r| r.split_once(':')) else {
            return self.flash("no Spotify link for this item");
        };
        let link = format!("https://open.spotify.com/{kind}/{id}");
        self.flash(if copy(&link) { "link copied".into() } else { link });
    }

    fn goto_show(&mut self, t: Track) {
        let Some(uri) = id_uri("show", t.album_id) else { return };
        self.open_show(uri, t.artists, Some(t.uri));
    }

    /// Enter on a row: play a track (queueing the whole list) or open an album/artist.
    pub fn activate(&mut self, i: usize) {
        if self.view.info.is_some() && i >= self.view.tracks.len() {
            return self.open_card(i);
        }
        if self.view.kind == Kind::Tracks { self.play_from_view(Some(i)) } else { self.open_link(i) }
    }
}

impl App {
    /// Rows currently listed (all of them unless filtering).
    pub fn shown(&self) -> Shown<'_> {
        match self.find.as_deref() {
            Some(q) if !q.is_empty() => Shown::Matches(&self.matches),
            _ if !self.view.order.is_empty() => Shown::Matches(&self.view.order),
            _ if self.view.info.is_some() => Shown::All(self.overview_len()),
            _ => Shown::All(self.view.len()),
        }
    }

    /// The row a view index is listed at, if it's listed.
    pub fn row_of(&self, i: usize) -> Option<usize> {
        match self.shown() {
            Shown::All(n) => (i < n).then_some(i),
            Shown::Matches(m) => m.iter().position(|&j| j == i),
        }
    }

    /// The open list is a playlist (or Liked Songs): its songs have dates added, and it sorts.
    pub fn dated(&self) -> bool {
        let v = &self.view;
        v.kind == Kind::Tracks && self.is_dated(&v.key)
    }

    /// Whether `key` (`liked`, a playlist's id or uri) is Liked Songs or one of their playlists,
    /// which `sort` orders.
    pub fn is_dated(&self, key: &str) -> bool {
        let id = key.strip_prefix("spotify:playlist:").unwrap_or(key);
        id == "liked" || self.playlists.iter().any(|p| p.id.as_deref() == Some(id))
    }

    /// Recompute the sorted order and the ctrl+f matches; call when the query, the sort or the
    /// open list changes.
    pub fn refilter(&mut self) {
        self.view.order = if self.dated() { self.sort.order(&self.view.tracks) } else { vec![] };
        self.matches.clear();
        let Some(q) = self.find.as_deref().filter(|q| !q.is_empty()) else { return };
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
        let view = &self.view;
        let rows: Box<dyn Iterator<Item = usize>> = if view.order.is_empty() { Box::new(0..view.len()) } else { Box::new(view.order.iter().copied()) };
        self.matches.extend(rows.filter(|&i| {
            let hay = view.haystack(i);
            words.iter().all(|w| hay.contains(w.as_str()))
        }));
    }

    /// Sort playlists as listed, newest added first, or oldest first; the cursor stays on its song.
    pub fn set_sort(&mut self, s: Sort) {
        let cur = self.selected_track();
        self.sort = s;
        let _ = fs::write(cache_dir().join("sort"), s.name());
        self.refilter();
        self.tr_state.select(cur.and_then(|i| self.row_of(i)).or(Some(0)));
        let what = match s {
            Sort::List => "as listed",
            Sort::Newest => "newest added first",
            Sort::Oldest => "oldest added first",
        };
        self.flash(format!("sorted {what}"));
    }

    /// Original track index under the cursor.
    pub fn selected_track(&self) -> Option<usize> {
        self.shown().get(self.tr_state.selected()?)
    }

    pub fn close_find(&mut self) {
        if self.focus == Focus::Playlists {
            let keep = self.wall_selected();
            self.find = None;
            if let Some(i) = keep {
                self.wall_pick(i);
            }
            return;
        }
        let orig = self.selected_track();
        self.find = None;
        self.tr_state.select(orig.or(Some(0)));
    }
}

impl App {
    /// How many rows the focused pane lists, and the cursor's.
    fn focused_rows(&self) -> (usize, Option<usize>) {
        match self.focus {
            Focus::Playlists if self.podcasts => (self.shows.len(), self.sh_state.selected()),
            Focus::Playlists => (self.playlists.len(), self.pl_state.selected()),
            Focus::Tracks => (self.shown().len(), self.tr_state.selected()),
        }
    }

    pub fn move_sel(&mut self, d: isize) {
        let (len, cur) = self.focused_rows();
        if len == 0 {
            return;
        }
        let to = (cur.unwrap_or(0) as isize).saturating_add(d);
        // single steps wrap around the ends; bigger jumps (page, top/bottom) stop at them
        let n = if d.abs() == 1 { to.rem_euclid(len as isize) } else { to.clamp(0, len as isize - 1) } as usize;
        match self.focus {
            Focus::Playlists if self.podcasts => self.sh_state.select(Some(n)),
            Focus::Playlists => self.pl_state.select(Some(n)),
            Focus::Tracks => self.tr_state.select(Some(n)),
        }
    }

    /// Page up (`dir < 0`) or down (`dir > 0`) respecting wall rows and visual overview order.
    pub fn page_move(&mut self, dir: isize) {
        if self.focus == Focus::Playlists {
            return self.wall_page(dir * 3);
        }
        if self.view.info.is_some() {
            for _ in 0..8 {
                if self.grid_move(0, dir).is_none() {
                    break;
                }
            }
            return;
        }
        self.move_sel(dir * 15);
    }

    /// Jump to top (`end = false`) or bottom (`end = true`) respecting wall & visual overview order.
    pub fn jump_end(&mut self, end: bool) {
        if self.focus == Focus::Playlists {
            return self.wall_jump(if end { 1 } else { -1 });
        }
        if self.view.info.is_some() {
            let order = self.overview_order();
            if let Some(&to) = if end { order.last() } else { order.first() } {
                self.tr_state.select(Some(to));
            }
            return;
        }
        self.move_sel(if end { isize::MAX / 2 } else { isize::MIN / 2 });
    }

    pub fn move_to_middle(&mut self) {
        if self.focus == Focus::Playlists {
            return self.wall_jump(0);
        }
        if self.view.info.is_some() {
            let order = self.overview_order();
            if let Some(&to) = order.get(order.len() / 2) {
                self.tr_state.select(Some(to));
            }
            return;
        }
        let (len, cur) = self.focused_rows();
        self.move_sel((len / 2) as isize - cur.unwrap_or(0) as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_result_says_what_it_is() {
        let artist = serde_json::json!({"uri": "spotify:artist:1", "name": "LikeWise", "genres": []});
        let h = found_hit("artist", &artist).unwrap();
        assert_eq!(h.link.sub, "Artist");
        assert_eq!(h.by, Some(("spotify:artist:1".into(), "LikeWise".into())));
        let album = serde_json::json!({"uri": "spotify:album:2", "name": "Likewise", "album_type": "single", "release_date": "2021-03-01", "artists": [{"uri": "spotify:artist:3", "name": "Chrmng"}]});
        let h = found_hit("album", &album).unwrap();
        assert_eq!(h.link.sub, "Single · Chrmng · 2021");
        assert_eq!(h.by, Some(("spotify:artist:3".into(), "Chrmng".into())));
    }
}
