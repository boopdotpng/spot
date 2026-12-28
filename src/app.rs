// The app's state: what's open, what's playing, and the main loop's message handling.

use crate::*;

/// Which of the two rooms is open: the wall of covers (playlists, podcasts), or a record: the
/// open list.
#[derive(PartialEq)]
pub enum Focus {
    Playlists,
    Tracks,
}

/// What a place on screen does when it's clicked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hot {
    Late(usize),  // a recently played one on the wall
    Tile(usize),  // a playlist (or podcast) on it
    Row(usize),   // a row of the open list
    Seek(u16, u16), // the seek bar: its left end and width
    Toggle,
    Stage,
    Shuffle,
    Repeat,
    Back,
}

/// Whose an album is: the names to show, and the artists among them to go to (uri, name), in
/// order from the first, as far as they're known.
#[derive(Clone)]
pub struct By {
    pub names: String,
    pub artists: Vec<(String, String)>,
}

impl By {
    /// Whose `t`'s album is, going by the song: its artists.
    pub fn of(t: &Track) -> By {
        By { names: t.artists.clone(), artists: artist_links(t) }
    }

    /// An album's own artists (see `read_album_by`); None when they aren't known.
    pub fn album(artists: Vec<(String, String)>) -> Option<By> {
        let names = artists.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ");
        (!artists.is_empty()).then_some(By { names, artists })
    }

    /// Whose `t`'s album likely is before its own artists are known: the song's first artist,
    /// not the features.
    pub fn lead(t: &Track) -> By {
        match id_uri("artist", t.artist_id).filter(|_| t.lead > 0) {
            Some(uri) => By::one(uri, t.artists[..t.lead].to_string()),
            None => By::of(t),
        }
    }

    /// Only the names known, not their pages.
    pub fn named(names: String) -> By {
        By { names, artists: Vec::new() }
    }

    /// One artist's.
    pub fn one(uri: String, name: String) -> By {
        By { names: name.clone(), artists: vec![(uri, name)] }
    }

    /// A search result or "appears on" card only knows the names: find the artists' pages among
    /// the album's songs, by a song with the same names, else one led by the first.
    pub fn find_artist(&mut self, tracks: &[Track]) {
        if !self.artists.is_empty() {
            return;
        }
        if let Some(t) = tracks.iter().find(|t| t.artists == self.names) {
            self.artists = artist_links(t);
        }
        if self.artists.is_empty() {
            self.artists = tracks.iter().find_map(|t| {
                let lead = &t.artists[..t.lead];
                let named = !lead.is_empty() && self.names.starts_with(lead);
                named.then(|| id_uri("artist", t.artist_id).map(|u| (u, lead.to_string()))).flatten()
            }).into_iter().collect();
        }
    }
}

/// A song's artists that have a page (uri, name), from the first up to one that doesn't.
pub fn artist_links(t: &Track) -> Vec<(String, String)> {
    t.credits().into_iter().map_while(|(n, id)| Some((id_uri("artist", id)?, n.to_string()))).collect()
}

pub struct View {
    pub id: u64,
    pub key: String,
    pub title: String,
    pub kind: Kind, // Tracks, or a list of album/artist links
    pub tracks: Arc<Vec<Track>>, // shared with the queue, so playing a big list doesn't copy it
    pub links: Vec<Link>,
    pub loading: bool,
    pub artist: Option<String>, // artist page (key = artist uri): name, for switching songs/releases
    pub releases: Vec<Link>,    // artist page: every release, of which `links` is the `filter`ed part
    pub filter: Releases,
    pub want: Option<String>,   // episode uri to select once it loads (goto show)
    pub order: Vec<usize>,      // the rows, sorted by date added; empty = as listed (see refilter)
    pub info: Option<Arc<ArtistInfo>>, // an artist's overview: `tracks` is its popular songs shown
    pub portrait: Option<String>, // artist pages: theirs, as last seen
    pub cover: Option<String>,  // external playlists / radios: their own cover art
    pub by: Option<By>,         // an album: whose it is
    pub about: Vec<String>,     // an album: its footer (see Msg::About)
    pub hit: Option<Hit>,       // a search of everything: its top result
    pub failed: Option<String>, // why it's empty: what loading it ran into
}

impl View {
    pub fn new(id: u64, key: String, title: String, kind: Kind) -> Self {
        View { id, key, title, kind, tracks: Arc::default(), links: vec![], loading: true, artist: None, releases: vec![], filter: Releases::All, want: None, order: vec![], info: None, portrait: None, cover: None, by: None, about: vec![], hit: None, failed: None }
    }
    pub fn len(&self) -> usize {
        if self.kind == Kind::Tracks { self.tracks.len() } else { self.links.len() }
    }
    pub fn haystack(&self, i: usize) -> String {
        match self.kind {
            Kind::Tracks => {
                let t = &self.tracks[i];
                format!("{} {} {}", t.name, t.artists, t.album)
            }
            _ => format!("{} {}", self.links[i].name, self.links[i].sub),
        }
        .to_lowercase()
    }
}

/// A list's cursor: the row it's on, if any.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Sel(Option<usize>);

impl Sel {
    pub fn with(i: impl Into<Option<usize>>) -> Self {
        Sel(i.into())
    }
    pub fn selected(&self) -> Option<usize> {
        self.0
    }
    pub fn select(&mut self, i: Option<usize>) {
        self.0 = i;
    }
    /// Keep the cursor on one of `n` rows (on the first if it had none).
    pub fn fit(&mut self, n: usize) {
        self.0 = Some(self.0.unwrap_or(0).min(n.saturating_sub(1)));
    }
}

/// Rows currently listed: the whole view, or the ctrl+f matches.
pub enum Shown<'a> {
    All(usize),
    Matches(&'a [usize]),
}

impl Shown<'_> {
    pub fn len(&self) -> usize {
        match self {
            Shown::All(n) => *n,
            Shown::Matches(m) => m.len(),
        }
    }
    /// Original index of the r-th listed row.
    pub fn get(&self, r: usize) -> Option<usize> {
        match self {
            Shown::All(n) => (r < *n).then_some(r),
            Shown::Matches(m) => m.get(r).copied(),
        }
    }
}

pub struct App {
    pub rt: tokio::runtime::Runtime,
    pub api: Arc<Api>,
    pub tx: mpsc::Sender<Msg>,
    pub cache: Cache,
    pub sess: tokio::sync::watch::Sender<Option<Session>>, // None while connecting
    pub players: [Arc<Player>; 2],
    pub active: usize,              // the deck playing `cur` (0 or 1)
    pub fading: Option<usize>,      // the other deck while it's fading out in a crossfade
    pub fade_until: Option<Instant>, // fallback deadline to stop the fading deck
    pub fade_left: Option<Duration>, // remaining fade deadline saved while paused mid-crossfade
    pub preloaded: Option<(usize, SpotifyUri)>, // what was preloaded and on which deck
    pub cur_ms: Option<u64>,        // actual audio duration from librespot's TrackChanged
    pub crossfade: u8,              // seconds to blend songs together, 0..=12; 0 = off
    pub crossfade_armed: bool,      // whether the current song should crossfade near its end
    pub _audio: Option<sink::Audio>, // keeps the audio output stream alive
    pub mixer: Arc<dyn Mixer>,
    pub media: Option<MediaControls>,

    pub playlists: Vec<Playlist>,
    pub pl_state: Sel,
    pub pinned: Vec<String>, // playlist ids kept at the top of the sidebar
    pub shows: Vec<Link>,    // the podcast sidebar: podcast_home(), then the followed shows
    pub recent: Vec<Link>,   // what was played lately, newest first: the ⌥Space launcher's empty bar
    pub recent_albums: HashMap<String, Link>, // the album each of those songs is on, by its uri
    pub played_history: Vec<Track>, // songs played recently, newest first (for `spot history`)
    pub history_play: u64,          // `plays` value last recorded into `played_history`
    pub sh_state: Sel,
    pub podcasts: bool,      // the sidebar lists podcasts (else playlists)
    pub view: View,
    pub view_seq: u64,                  // last view id handed out
    pub history: Vec<(View, usize)>,    // views to go back to (esc), with their selected row
    pub ahead: Vec<(View, usize)>,      // and to go forward to again, having gone back (`]`)
    pub grid_cols: std::cell::Cell<usize>, // cards to a line on artist pages, as the terminal last laid them out
    pub releases: Releases,             // which releases new artist pages list (remembered)
    pub tr_state: Sel,
    pub tr_off: usize, // the right pane's first line on screen (the terminal keeps the cursor in view)
    pub focus: Focus,
    pub input: Option<String>,
    pub live_search: bool, // the open view is this prompt's results, so the next ones replace it
    pub search_at: Option<Instant>, // typing stopped: search then
    pub search_task: Option<tokio::task::AbortHandle>, // the last search, while its pages come in
    pub find: Option<String>, // ctrl+f filter over the open track list
    pub matches: Vec<usize>,  // view indices matching `find`, kept current by refilter()
    pub sort: Sort,           // playlists' order: as listed, or by date added (remembered)
    pub shuffle: bool,
    pub repeat: Repeat,
    pub fails: usize, // consecutive unplayable tracks, so repeat-all can't spin forever
    pub queue: Option<Queue>, // the list playing
    pub upnext: Vec<Track>,   // the queue (`e`, `spot queue add`): plays before the list carries on
    pub queued: Option<Track>, // the queued song playing now, taken off `upnext` (the list waits)
    pub cur: Option<SpotifyUri>,
    pub episode: Option<Track>,         // `cur` if it's an episode
    pub continuing: Vec<Track>,         // episodes part way through, last played first
    pub progress: HashMap<String, u64>, // where episodes were left, by uri (ms, or HEARD)
    pub loaded: bool, // `cur` is loaded into the player (it waits for the session)
    pub load_at: Option<Instant>, // manual skip in progress: hold off loading `cur` until then
    pub playing: bool,
    pub pos_ms: u64,
    pub pos_at: Option<Instant>,
    pub status: String,
    pub note: Option<(String, Instant)>, // brief popup and when it disappears
    pub retried: bool,
    pub settings: settings::Settings,
    pub vol: u16,               // user volume
    pub want_play: bool,        // intent, flips immediately (playing lags until the player confirms)
    pub fade_gen: Arc<std::sync::atomic::AtomicU64>, // bumps cancel a pause waiting on its fade
    pub fader: Arc<crate::sink::Fader>,              // the pause / resume fade, on the audio thread
    pub vol_until: Option<Instant>, // volume meter shows until then, after a change
    pub help: bool,                 // key help at the bottom
    pub liked: Arc<HashSet<String>>, // the songs in Liked Songs (as last fetched), for their hearts (shared with the launcher's lookups)
    pub picker: Option<Picker>,     // `t`: which of Liked Songs and their playlists a song goes in
    pub lastfm: Option<Arc<LastFm>>,
    pub listen: Option<Listen>, // current play, for scrobbling (only with lastfm)
    pub plays: u64,             // bumped per song started, so `spot watch` can tell plays apart
    pub heard: bool,            // the song playing has gone into the recently played (HEARD_MS in)
    pub finished: bool,         // the queue ran out
    pub ctl: ctl::State,
    pub quit: bool,
    pub terminal: Option<terminal::Display>, // the attached TUI, if one is
    pub art: art::Art,
    pub light: light::Light, // what the TUI is lit by: the cover's colors, and the sound
    pub hits: Vec<(ratatui::layout::Rect, Hot)>, // what a click does, by where the last frame put it (later ones on top)
    pub late: Option<usize>, // the wall's cursor is on this recently played one (else on pl_state's list)
    pub wall_cols: usize, // tiles to a line on the wall, as last laid out
    pub wall_off: usize,  // its first line of tiles on screen
    pub from_wall: bool,  // the search being typed was started from the wall: esc goes back there
    pub act_on_load: Option<u64>, // a search enter was pressed on before its results came: play its top result once they do
    pub shuffle_on_load: Option<u64>, // a view to shuffle and play once it's all loaded
    pub connect: Option<connect::Connect>, // being a Spotify Connect device, once the session is up
    pub start_at: Option<(u64, bool)>, // where the next song played starts (ms), and whether playing: a Connect play or transfer
}

impl App {
    /// Act on one message from the main loop's channel.
    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Key(k) => self.on_press(k),
            Msg::Attach(a) => self.attach_terminal(a),
            Msg::Terminal { id, event } => self.terminal_event(id, event),
            Msg::Scheme(light) => {
                // what it says goes only until its background is known: one can be light in a dark system
                if bg_hex().is_none() {
                    LIGHT.store(light, std::sync::atomic::Ordering::Relaxed);
                }
                // the background changed with it: ask for the new one (answered as Msg::Background)
                self.query_background();
            }
            Msg::Background(bg) => {
                BG.store(bg, std::sync::atomic::Ordering::Relaxed);
                LIGHT.store(canvas::luma(canvas::rgb(bg)) > 0.5, std::sync::atomic::Ordering::Relaxed);
            }
            Msg::Player(deck, ev) => self.on_player(deck, ev),
            Msg::Playlists(mut p) => {
                let n = p.len();
                pin_order(&mut p, &self.pinned);
                self.playlists = p;
                self.pl_state.fit(n);
            }
            Msg::Shows(s) => {
                self.shows = podcast_home().into_iter().chain(s).collect();
                let n = self.shows.len();
                self.sh_state.fit(n);
            }
            Msg::Replace { view, tracks } => {
                if self.view_mut(view).is_some_and(|v| v.key == "liked") {
                    self.liked = Arc::new(tracks.iter().map(|t| t.uri.clone()).collect());
                }
                // keep the cursor on the same song (unless it's at the top, where new likes land)
                let keep = (view == self.view.id && self.find.is_none())
                    .then(|| self.selected_track().filter(|&i| i > 0).and_then(|i| self.view.tracks.get(i)).map(|t| t.uri.clone()))
                    .flatten();
                let Some(v) = self.view_mut(view) else { return };
                v.tracks = tracks;
                if view != self.view.id {
                    return;
                }
                self.refilter();
                let sel = keep
                    .and_then(|u| self.view.tracks.iter().position(|t| t.uri == u))
                    .and_then(|i| self.row_of(i))
                    .or(self.tr_state.selected())
                    .map(|s| s.min(self.shown().len().saturating_sub(1)));
                self.tr_state.select(sel);
            }
            Msg::Connected(Ok(s)) => self.on_connected(s),
            Msg::Connected(Err(e)) => {
                log::error!("audio session: {e}");
                self.status = e;
            }
            Msg::Open { uri, name, cover } => self.open_found_playlist(uri, name, cover),
            Msg::RecentCover(uri, cover) => {
                let mut changed = false;
                for l in &mut self.recent {
                    if l.uri == uri && l.image.as_deref() != Some(cover.as_str()) {
                        l.image = Some(cover.clone());
                        changed = true;
                    }
                }
                if changed {
                    save_recent(&self.recent, &self.recent_albums);
                }
            }
            Msg::Status(e) => {
                log::info!("status: {e}");
                self.status = e;
            }
            Msg::Tracks { view, tracks, done } => {
                let Some(v) = self.view_mut(view) else { return };
                if !tracks.is_empty() {
                    Arc::make_mut(&mut v.tracks).extend(tracks);
                    if let Some(by) = &mut v.by {
                        by.find_artist(&v.tracks);
                    }
                }
                v.loading = !done;
                if done {
                    trim_heap();
                }
                if view != self.view.id {
                    return;
                }
                if done && self.shuffle_on_load == Some(view) {
                    self.shuffle_on_load = None;
                    self.play_from_view(None);
                }
                self.refilter();
                if self.tr_state.selected().is_none() && !self.view.tracks.is_empty() {
                    self.tr_state.select(Some(0));
                }
                if self.act_on_load == Some(view) && (done || !self.view.tracks.is_empty()) {
                    self.act_on_found();
                }
                // goto show: land on the episode we came from
                if self.find.is_none()
                    && let Some(w) = &self.view.want
                    && let Some(i) = self.view.tracks.iter().position(|t| &t.uri == w)
                {
                    self.tr_state.select(self.row_of(i));
                    self.view.want = None;
                }
            }
            Msg::About { view, about, artists } => {
                if let Some(v) = self.view_mut(view) {
                    v.about = about;
                    if let Some(by) = By::album(artists) {
                        v.by = Some(by);
                    }
                }
            }
            Msg::Links { view, links, done } => {
                let Some(v) = self.view_mut(view) else { return };
                if v.artist.is_some() {
                    let f = v.filter;
                    v.links.extend(links.iter().filter(|l| f.keeps(l)).cloned());
                    v.releases.extend(links);
                } else {
                    v.links.extend(links);
                }
                v.loading = !done;
                if view != self.view.id {
                    return;
                }
                self.refilter();
                // the cursor lands on the first row once there is one
                if self.tr_state.selected().is_none() && !self.view.links.is_empty() {
                    self.tr_state.select(Some(0));
                }
            }
            Msg::ReplaceLinks { view, links } => {
                let keep = (view == self.view.id)
                    .then(|| self.selected_track().and_then(|i| self.view.links.get(i)).map(|l| l.uri.clone()))
                    .flatten();
                let Some(v) = self.view_mut(view) else { return };
                let f = v.filter;
                v.links = links.iter().filter(|l| f.keeps(l)).cloned().collect();
                v.releases = links;
                if view != self.view.id {
                    return;
                }
                self.refilter();
                let sel = keep
                    .and_then(|u| self.view.links.iter().position(|l| l.uri == u))
                    .or(self.tr_state.selected())
                    .map(|s| s.min(self.shown().len().saturating_sub(1)));
                self.tr_state.select(sel);
            }
            Msg::Artist { view, info } => {
                let Some(v) = self.view_mut(view) else { return };
                if v.info.is_none() {
                    return;
                }
                v.info = Some(info);
                v.set_top();
                if view == self.view.id {
                    let n = self.overview_len();
                    self.tr_state.fit(n);
                }
            }
            Msg::Found { view, found } => {
                let Some(v) = self.view_mut(view) else { return };
                let (hit, info) = *found;
                let by = hit.as_ref().and_then(|h| h.by.clone());
                v.hit = hit;
                v.info = Some(Arc::new(info));
                v.set_top();
                v.loading = false;
                // more by the top result's artist: from their releases as last seen, looked up
                // when that's never or a day ago
                let mut stale = None;
                if let Some((uri, _)) = by {
                    let path = releases_path(&uri);
                    v.set_more(read_links(&path));
                    let fresh = fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(86400)));
                    stale = (!fresh).then_some(uri);
                }
                if view == self.view.id {
                    // the cursor starts on the top result
                    let first = self.blocks().first().map_or(0, |b| b.start);
                    self.tr_state.select(Some(first));
                    if self.act_on_load == Some(view) {
                        self.act_on_found();
                    }
                }
                if let Some(uri) = stale {
                    self.rt.spawn(more_by(self.sess.subscribe(), self.tx.clone(), view, uri));
                }
            }
            Msg::More { view, links } => {
                if let Some(v) = self.view_mut(view).filter(|v| v.is_search_all()) {
                    v.set_more(links);
                }
            }
            Msg::Failed { view, error } => {
                log::error!("{error}");
                let Some(v) = self.view_mut(view) else { return };
                v.loading = false;
                v.failed = Some(error);
            }
            Msg::Error(e) => {
                log::error!("{e}");
                self.status = e;
            }
            Msg::Media(ev) => {
                log::debug!("media control: {ev:?}");
                self.on_media(ev);
            }
            Msg::Relogin(true) => {
                log::warn!("Web API refresh token rejected, logging in through the browser");
                self.status = "Spotify login expired, approve it in your browser…".into();
            }
            Msg::Relogin(false) => {
                if self.status.starts_with("Spotify login expired") {
                    self.status.clear();
                }
            }
            Msg::Ctl(req, reply) => self.on_ctl(req, reply),
            Msg::Loaded(reply, then, list) => self.on_loaded(reply, then, list),
            Msg::Watch(w) => self.watch(w),
            Msg::Art(key, art) => self.on_art(key, art),
            Msg::Cover(url, cover, raw) => self.on_cover(url, cover, raw),
            Msg::Lyrics(uri, words) => self.on_lyrics(uri, words),
            Msg::Mouse(m) => self.on_mouse(m),
            Msg::Focused(on) => self.light.focused = on,
            Msg::Saved(s) => self.on_saved(s),
            Msg::Has { key, uri, has } => self.on_has(&key, &uri, has),
            Msg::LikedSongs(tracks) => {
                self.liked = Arc::new(tracks.iter().map(|t| t.uri.clone()).collect());
                if self.view.key == "liked" {
                    let _ = self.tx.send(Msg::Replace { view: self.view.id, tracks });
                }
            }
            Msg::Remote(r) => self.on_remote(r),
            Msg::Quit => self.quit = true,
        }
    }

    /// Pin a playlist to the top of the sidebar, or put it back where Spotify lists it. The
    /// selection stays on the same playlist.
    pub fn toggle_pin(&mut self, i: usize) {
        let Some((id, name)) = self.playlists.get(i).and_then(|p| Some((p.id.clone()?, p.name.clone()))) else { return };
        let selected = self.pl_state.selected().and_then(|s| self.playlists.get(s)).map(Playlist::key);
        let pinned = match self.pinned.iter().position(|x| *x == id) {
            Some(at) => {
                self.pinned.remove(at);
                false
            }
            None => {
                self.pinned.push(id);
                true
            }
        };
        save_pinned(&self.pinned);
        pin_order(&mut self.playlists, &self.pinned);
        if let Some(k) = selected {
            self.pl_state.select(self.playlists.iter().position(|p| p.key() == k));
        }
        self.flash(format!("{} {name}", if pinned { "pinned" } else { "unpinned" }));
    }
}
