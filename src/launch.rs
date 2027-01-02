// What the ⌥Space launcher (mac/Launcher.swift) asks the player, over the same socket as the
// command line: `spot launcher status | lists | search <words> | songs <uri> | song <uri> | radio <uri> [cover] | play <uri> | from <list> <song> | queue <uri> | has <uri>`. Every answer is
// tab-separated rows, for a program rather than a person, so it isn't in `spot help`.
//
// A result row: uri, name, subtitle, cover url, ms (0 for what isn't a song), explicit (1 or
// empty), section, inside an album the song's track number, an album's year, liked (1 or empty:
// the song's in Liked Songs), and on `lists`, for their playlists, editable (1: songs can be
// added to it).

use crate::{ctl::{Fail, Reply, Then}, *};

/// Recently played entries from one album (its songs, and the album itself) that show as just the
/// album.
const ALBUM_AFTER: usize = 2;

/// Popular songs atop an artist's page in the launcher, before their discography.
const ARTIST_TOP: usize = 3;

/// Fields joined by tabs, with any tabs or newlines inside them made spaces.
fn tsv_row(fields: &[&str]) -> String {
    fields.iter().map(|f| f.replace(['\t', '\n'], " ")).collect::<Vec<_>>().join("\t")
}

/// An image near 300 px from a Web API item's `images`.
fn cover(v: &Value) -> String {
    let images = v["images"].as_array().map_or(&[][..], Vec::as_slice);
    let near = images.iter().min_by_key(|i| i["width"].as_u64().unwrap_or(0).abs_diff(300));
    near.and_then(|i| i["url"].as_str()).unwrap_or("").into()
}

/// Rows filled out to the liked field (the tenth), which is set for a liked song.
fn mark_liked(rows: Vec<String>, liked: &HashSet<String>) -> Vec<String> {
    rows.into_iter()
        .map(|r| {
            let (n, uri) = (r.split('\t').count(), r.split('\t').next().unwrap_or(""));
            let on = if liked.contains(uri) { "1" } else { "" };
            format!("{r}{}{on}", "\t".repeat(10usize.saturating_sub(n).max(1)))
        })
        .collect()
}

/// A song's radio, a playlist: shown with the song's cover.
fn radio_row(uri: &str, name: &str, cover: &str) -> String {
    tsv_row(&[uri, name, "Radio", cover, "0", "", "Radio"])
}

fn link_row(l: &Link, section: &str) -> String {
    tsv_row(&[&l.uri, &l.name, &l.sub, l.image.as_deref().unwrap_or(""), "0", "", section])
}

/// One of an artist's releases, its year (which leads its subtitle) a field of its own: the
/// launcher shows it on the right, where a song's length goes. "2004 album · 11 songs" is
/// "Album · 11 songs".
fn release_row(l: &Link, section: &str) -> String {
    let (year, rest) = match l.sub.split_once(' ') {
        Some((y, rest)) if y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()) => (y, rest),
        _ => ("", l.sub.as_str()),
    };
    let mut c = rest.chars();
    let sub: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    tsv_row(&[&l.uri, &l.name, &sub, l.image.as_deref().unwrap_or(""), "0", "", section, "", year])
}

/// The recently played, newest first, as one section: an album with ALBUM_AFTER or more
/// entries (songs of its heard lately, or itself played as an album) is there once, as the album,
/// where the newest of them is. `albums`: the album each song is on, by the song's uri. `now`:
/// the song playing, which is left out: it's on show already, and the first here is the one before.
fn recent_rows(recent: &[Link], albums: &HashMap<String, Link>, now: Option<&str>) -> Vec<String> {
    recent_links(recent, albums, now).iter().map(|l| link_row(l, "Recent")).collect()
}

/// Those as links (the TUI's wall shows them too).
pub fn recent_links(recent: &[Link], albums: &HashMap<String, Link>, now: Option<&str>) -> Vec<Link> {
    let mut heard: HashMap<&str, usize> = HashMap::new();
    for l in recent {
        *heard.entry(albums.get(&l.uri).unwrap_or(l).uri.as_str()).or_default() += 1;
    }
    let mut shown = HashSet::new();
    let mut rows = vec![];
    for l in recent.iter().filter(|l| Some(l.uri.as_str()) != now) {
        let row = match albums.get(&l.uri).filter(|a| heard[a.uri.as_str()] >= ALBUM_AFTER) {
            Some(a) => a.clone(),
            // the subtitle says it's a song: just whose
            None if is_song(&l.uri) => Link { sub: l.sub.split_once(" · ").map_or(l.sub.as_str(), |(_, by)| by).into(), ..l.clone() },
            None => l.clone(),
        };
        if shown.insert(row.uri.clone()) {
            rows.push(row);
        }
    }
    rows
}

/// `launcher levels`: the sound, as a line of 16 frequency bands (low to high) and a beat, each
/// 0 to 99, twenty times a second until the launcher hangs up. It listens on this connection's
/// own thread, so the player's main loop isn't woken for it.
pub fn levels(mut conn: std::os::unix::net::UnixStream) {
    use std::io::Write;
    let _ = conn.set_write_timeout(Some(Duration::from_millis(200)));
    let mut ear = tap::Ear::default();
    if writeln!(conn, "0").is_err() {
        return;
    }
    loop {
        let s = ear.listen();
        let each = tap::BANDS / 16;
        let bands = s.bands.chunks(each).map(|b| b.iter().sum::<f32>() / each as f32);
        let line: Vec<String> = bands.chain([s.beat]).map(|v| ((v * 99.0) as u32).min(99).to_string()).collect();
        if writeln!(conn, "{}", line.join("\t")).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl App {
    pub fn launcher_cmd(&mut self, args: Vec<String>, reply: &Reply) -> Result<Option<String>, Fail> {
        let usage = || (2, "launcher: status, lists, search <words>, resolve <url|uri>, songs <uri>, song <uri>, radio <uri> [cover], play <uri>, from <list> <song>, queue <uri>, playnext <uri>, upnext, jump <n>, dequeue <n>, move <from> <to>, or has <uri>".to_string());
        let (sub, rest) = args.split_first().ok_or_else(usage)?;
        match sub.as_str() {
            // playing (1 or empty), name, artists, uri, cover url, position ms, length ms,
            // shuffle (1 or empty), repeat (off, all, one), liked (1 or empty), volume (0-100),
            // menubar (1 or empty); nothing playing is no line
            "status" => {
                let on = |b: bool| if b { "1" } else { "" };
                let vol = self.vol_pct().to_string();
                let mb = on(self.settings.menubar);
                let row = |t: &Track| {
                    let pos = self.position().min(t.ms).to_string();
                    tsv_row(&[on(self.want_play), &t.name, &t.artists, &t.uri, t.cover.as_deref().unwrap_or(""), &pos, &t.ms.to_string(), on(self.shuffle), self.repeat.name(), on(self.liked.contains(&t.uri)), &vol, mb])
                };
                Ok(Some(self.now().map(row).unwrap_or_default()))
            }
            // what was played lately (lists started, songs heard for HEARD_MS or more), newest
            // first, then all of your playlists (the launcher matches them as you type)
            "lists" => {
                let recent = mark_liked(recent_rows(&self.recent, &self.recent_albums, self.now().map(|t| t.uri.as_str())), &self.liked);
                let mine = self.playlists.iter().map(|p| {
                    let l = Link { uri: p.uri(), name: p.name.clone(), sub: "Playlist".into(), single: false, image: p.image.clone() };
                    // ⌘P lists those songs can be added to
                    let row = mark_liked(vec![link_row(&l, "Your playlists")], &self.liked).remove(0);
                    format!("{row}\t{}", if p.mine { "1" } else { "" })
                });
                Ok(Some(recent.into_iter().chain(mine).collect::<Vec<_>>().join("\n")))
            }
            "search" => {
                let q = rest.join(" ");
                let q = q.trim();
                if q.is_empty() {
                    return Err(usage());
                }
                if let Some((kind, id)) = parse_spotify_link(q) {
                    return self.launcher_resolve(kind, id, reply);
                }
                let (ty, term) = parse_search_filter(q);
                if term.is_empty() {
                    return Ok(Some(String::new()));
                }
                let (api, term, reply, liked) = (self.api.clone(), term.to_string(), reply.clone(), self.liked.clone());
                self.rt.spawn(async move {
                    let res = match ty {
                        Some(ty) => {
                            let mut items = vec![];
                            match search(&api, &term, ty, 10, |page, _| items.extend(page.iter().cloned())).await {
                                Err(e) => (1, e),
                                Ok(()) => (0, mark_liked(typed_rows(ty, &items), &liked).join("\n")),
                            }
                        }
                        None => match search_all(&api, &term, 8).await {
                            Err(e) => (1, e),
                            Ok(v) => (0, mark_liked(mixed_rows(&term, &v), &liked).join("\n")),
                        },
                    };
                    let _ = reply.send(res);
                });
                Ok(None)
            }
            "resolve" => {
                let raw = rest.join(" ");
                let Some((kind, id)) = parse_spotify_link(raw.trim()) else {
                    return Err((1, "not a Spotify link".into()));
                };
                self.launcher_resolve(kind, id, reply)
            }
            "upnext" => {
                let row = |t: &Track, section: &str, idx: usize| {
                    tsv_row(&[&t.uri, &t.name, &t.artists, t.cover.as_deref().unwrap_or(""), &t.ms.to_string(), if t.explicit { "1" } else { "" }, section, &(idx + 1).to_string()])
                };
                let queued = self.upnext.iter().enumerate().map(|(i, t)| row(t, "Queued", i));
                let base = self.upnext.len();
                let next_label = self.queue.as_ref().map(|q| format!("Next from {}", q.name)).unwrap_or_else(|| "Next".into());
                let upcoming = self.queue.iter().flat_map(Queue::upcoming).take(20).enumerate().map(|(i, t)| row(t, &next_label, base + i));
                let rows = mark_liked(queued.chain(upcoming).collect(), &self.liked);
                Ok(Some(rows.join("\n")))
            }
            "jump" => {
                let Some(n) = rest.first().and_then(|s| s.parse::<usize>().ok()) else { return Err(usage()) };
                match n.checked_sub(self.upnext.len()) {
                    None => self.play_queued(n),
                    Some(after) => self.play_upcoming(after),
                }
                Ok(Some(String::new()))
            }
            "dequeue" => {
                let Some(n) = rest.first().and_then(|s| s.parse::<usize>().ok()) else { return Err(usage()) };
                match self.dequeue(n) {
                    Some(t) => Ok(Some(t.name)),
                    None => Err((1, "only queued songs can be removed".into())),
                }
            }
            "move" => {
                let [from, to] = &rest[..] else { return Err(usage()) };
                let (Ok(from), Ok(to)) = (from.parse::<usize>(), to.parse::<usize>()) else { return Err(usage()) };
                if from >= self.upnext.len() || to >= self.upnext.len() {
                    return Err((1, "only queued songs can be reordered".into()));
                }
                let item = self.upnext.remove(from);
                self.upnext.insert(to, item);
                self.queue_changed();
                Ok(Some(String::new()))
            }
            // ⏎ on a result: Liked Songs or one of their playlists plays shuffled, anything else
            // (a radio, say) as `play` would
            "play" => {
                let [uri] = &rest[..] else { return Err(usage()) };
                let shuffle = uri == "liked" || self.playlists.iter().any(|p| p.uri() == *uri);
                self.load(vec![uri.clone()], Then::Play { from: None, shuffle, at: None, sorted: false }, reply.clone());
                Ok(None)
            }
            // ⏎ on a song inside a list: the list from that song on, in the order → listed it
            "from" => {
                let [list, song] = &rest[..] else { return Err(usage()) };
                self.load(vec![list.clone()], Then::Play { from: Some(song.clone()), shuffle: false, at: None, sorted: true }, reply.clone());
                Ok(None)
            }
            // ⌘⏎: after what's queued
            "queue" => {
                if rest.is_empty() {
                    return Err(usage());
                }
                let mut uris: Vec<String> = self.upnext.iter().map(|t| t.uri.clone()).collect();
                uris.extend(rest.iter().cloned());
                self.queue_cmd(uris, reply).map(|r| r.map(|_| String::new()))
            }
            // ⇧⏎: right after the current song (front of the queue)
            "playnext" => {
                if rest.is_empty() {
                    return Err(usage());
                }
                let mut uris: Vec<String> = rest.to_vec();
                uris.extend(self.upnext.iter().map(|t| t.uri.clone()));
                self.queue_cmd(uris, reply).map(|r| r.map(|_| String::new()))
            }
            // ⌘P's ✓ marks: which of Liked Songs and their playlists have the song, as Spotify
            // says (all asked at once), a uri a line (`liked` for Liked Songs)
            "has" => {
                let [uri] = &rest[..] else { return Err(usage()) };
                let (api, sess, reply) = (self.api.clone(), self.sess.subscribe(), reply.clone());
                let asks: Vec<_> = self
                    .dests()
                    .into_iter()
                    .map(|d| {
                        let (api, sess, uri) = (api.clone(), sess.clone(), uri.clone());
                        self.rt.spawn(async move { has_song(&api, sess, &d, &uri).await.unwrap_or(false).then_some(d) })
                    })
                    .collect();
                self.rt.spawn(async move {
                    let mut out = vec![];
                    for a in asks {
                        if let Ok(Some(d)) = a.await {
                            out.push(d.id.map_or_else(|| "liked".to_string(), |id| format!("spotify:playlist:{id}")));
                        }
                    }
                    let _ = reply.send((0, out.join("\n")));
                });
                Ok(None)
            }
            "songs" => {
                let Some(uri) = rest.first().cloned() else { return Err(usage()) };
                self.songs(uri, reply);
                Ok(None)
            }
            "song" => {
                let Some(uri) = rest.first().cloned() else { return Err(usage()) };
                self.song_page(uri, reply);
                Ok(None)
            }
            // ⌘R: a song's radio, as the row to open (its songs, with `songs`) or play. `cover`:
            // the song's, which the row shows
            "radio" => {
                let Some(uri) = rest.first().cloned() else { return Err(usage()) };
                let cover = rest.get(1).cloned().unwrap_or_default();
                let (sess, reply) = (self.sess.subscribe(), reply.clone());
                self.rt.spawn(async move {
                    let station = match ready(sess).await {
                        Ok(session) => radio_station(&session, &uri).await,
                        Err(e) => Err(e),
                    };
                    let _ = reply.send(match station {
                        Ok((uri, name, p)) => (0, radio_row(&uri, &name, playlist_cover(&p).as_deref().unwrap_or(&cover))),
                        Err(e) => (1, e),
                    });
                });
                Ok(None)
            }
            _ => Err(usage()),
        }
    }

    /// Resolve a Spotify link/URI (`track`, `album`, `artist`, `playlist`, `show`, `episode`)
    /// into a single launcher row.
    fn launcher_resolve(&mut self, kind: &'static str, id: String, reply: &Reply) -> Result<Option<String>, Fail> {
        let (api, reply, liked) = (self.api.clone(), reply.clone(), self.liked.clone());
        self.rt.spawn(async move {
            let url = format!("{API}/{kind}s/{id}");
            let res = match api.get(&url).await {
                Err(e) => (1, format!("couldn't open link: {e}")),
                Ok(v) => match format_item(kind, &v, "From link", true) {
                    Some(row) => (0, mark_liked(vec![row], &liked).join("\n")),
                    None => (1, "couldn't read Spotify link".into()),
                },
            };
            let _ = reply.send(res);
        });
        Ok(None)
    }

    /// → on a song in the launcher: its album, then each of its artists, to go to either, then
    /// its radio.
    /// Portraits of artists not seen before take one more lookup before answering; their pages
    /// are fetched after, so → on one opens at once.
    fn song_page(&mut self, uri: String, reply: &Reply) {
        let (api, sess, reply) = (self.api.clone(), self.sess.subscribe(), reply.clone());
        self.rt.spawn(async move {
            let t = match resolve(api, sess.clone(), &uri, None).await {
                Ok((_, _, mut t)) if !t.is_empty() => t.remove(0),
                Ok(_) => return drop(reply.send((1, "song not found".into()))),
                Err(e) => return drop(reply.send((1, e))),
            };
            let artists: Vec<(String, String, Option<String>)> = t
                .credits()
                .into_iter()
                .filter_map(|(name, id)| {
                    let uri = id_uri("artist", id)?;
                    let portrait = read_artist(&uri).and_then(|i| i.portrait);
                    Some((uri, name.to_string(), portrait))
                })
                .collect();
            let unseen: Vec<String> = artists.iter().filter(|a| a.2.is_none()).map(|a| a.0.clone()).collect();
            let mut found = HashMap::new();
            let mut station = None;
            if let Ok(session) = ready(sess.clone()).await {
                // the portraits and the radio asked at once
                let portraits = async { if unseen.is_empty() { Ok(HashMap::new()) } else { batch_meta::<PbArtist>(&session, &unseen, ExtensionKind::ARTIST_V4).await } };
                let (meta, radio) = tokio::join!(portraits, radio_station(&session, &uri));
                for (uri, a) in meta.unwrap_or_default() {
                    if let Some(p) = image_url(&a.portrait_group.image).or_else(|| image_url(&a.portrait)) {
                        found.insert(uri, p);
                    }
                }
                station = radio.inspect_err(|e| log::warn!("radio of {uri}: {e}")).ok();
            }
            let mut rows = vec![];
            if let Some(album) = id_uri("album", t.album_id) {
                rows.push(tsv_row(&[&album, &t.album, "Album", t.cover.as_deref().unwrap_or(""), "0", "", "Album"]));
            }
            for (uri, name, portrait) in &artists {
                let portrait = portrait.as_deref().or(found.get(uri).map(String::as_str)).unwrap_or("");
                rows.push(tsv_row(&[uri, name, "Artist", portrait, "0", "", "Artists"]));
            }
            if let Some((uri, name, p)) = station {
                let img = playlist_cover(&p).or_else(|| t.cover.clone());
                rows.push(radio_row(&uri, &name, img.as_deref().unwrap_or("")));
            }
            let _ = reply.send((0, rows.join("\n")));
            for artist in unseen {
                let (nobody, _) = mpsc::channel();
                artist_overview(sess.clone(), nobody, 0, artist, None).await;
            }
        });
    }

    /// An album or playlist's songs, for → in the launcher; an artist's page: their popular
    /// songs, then their albums and singles (each opens with → again).
    /// Liked Songs and their playlists come in the order the TUI sorts them (`v`).
    fn songs(&mut self, uri: String, reply: &Reply) {
        let (api, sess, reply, liked) = (self.api.clone(), self.sess.subscribe(), reply.clone(), self.liked.clone());
        let sort = if self.is_dated(&uri) { self.sort } else { Sort::List };
        self.rt.spawn(async move {
            let song = |t: &Track, sub: &str, section: &str, n: &str| {
                tsv_row(&[&t.uri, &t.name, sub, t.cover.as_deref().unwrap_or(""), &t.ms.to_string(), if t.explicit { "1" } else { "" }, section, n])
            };
            if uri.starts_with("spotify:artist:") {
                let mut info = read_artist(&uri);
                if info.is_none() {
                    let (nobody, _) = mpsc::channel();
                    artist_overview(sess, nobody, 0, uri.clone(), None).await;
                    info = read_artist(&uri);
                }
                let _ = reply.send(match info {
                    None => (1, "couldn't get their page".into()),
                    Some(i) => {
                        let top = i.top.iter().take(ARTIST_TOP).map(|t| song(t, &t.album, "Popular", ""));
                        let albums = i.releases.iter().filter(|l| !l.single).map(|l| release_row(l, "Albums"));
                        let singles = i.releases.iter().filter(|l| l.single).map(|l| release_row(l, "Singles"));
                        (0, mark_liked(top.chain(albums).chain(singles).collect(), &liked).join("\n"))
                    }
                });
                return;
            }
            let album = uri.starts_with("spotify:album:");
            let _ = reply.send(match resolve(api, sess, &uri, None).await {
                Err(e) => (1, e),
                Ok((_, _, t)) => {
                    let row = |t: &Track| song(t, &t.artists, "", &if album && t.number > 0 { t.number.to_string() } else { String::new() });
                    let order = sort.order(&t);
                    let rows: Vec<String> = if order.is_empty() { t.iter().map(row).collect() } else { order.iter().map(|&i| row(&t[i])).collect() };
                    (0, mark_liked(rows, &liked).join("\n"))
                }
            });
        });
    }
}

/// Parse launcher search prefixes: `@artist`, `a:album`, `#playlist`, `p:podcast`, `s:song`.
fn parse_search_filter(q: &str) -> (Option<&'static str>, &str) {
    let q = q.trim();
    if let Some(rest) = q.strip_prefix('@') {
        return (Some("artist"), rest.trim());
    }
    if let Some(rest) = q.strip_prefix('#') {
        return (Some("playlist"), rest.trim());
    }
    if let Some((prefix, rest)) = q.split_once(':') {
        let ty = match prefix.to_ascii_lowercase().as_str() {
            "a" | "album" => Some("album"),
            "p" | "pod" | "podcast" | "show" => Some("show"),
            "s" | "song" | "t" | "track" => Some("track"),
            "ar" | "artist" => Some("artist"),
            "pl" | "playlist" => Some("playlist"),
            _ => None,
        };
        if let Some(ty) = ty {
            return (Some(ty), rest.trim());
        }
    }
    (None, q)
}

/// Extract `(kind, id)` from an `open.spotify.com/...` URL or `spotify:<kind>:<id>` URI.
fn parse_spotify_link(raw: &str) -> Option<(&'static str, String)> {
    let s = raw.trim();
    let kind_of = |k: &str| match k {
        "track" => Some("track"),
        "album" => Some("album"),
        "artist" => Some("artist"),
        "playlist" => Some("playlist"),
        "show" => Some("show"),
        "episode" => Some("episode"),
        _ => None,
    };
    if let Some(rest) = s.strip_prefix("spotify:") {
        let mut parts = rest.split(':');
        let kind = kind_of(parts.next()?)?;
        let id = parts.next()?.trim();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Some((kind, id.to_string()));
        }
        return None;
    }
    let rest = s
        .strip_prefix("https://open.spotify.com/")
        .or_else(|| s.strip_prefix("http://open.spotify.com/"))
        .or_else(|| s.strip_prefix("open.spotify.com/"))?;
    let mut parts = rest.split(['/', '?', '#']).filter(|p| !p.is_empty() && !p.starts_with("intl-"));
    let kind = kind_of(parts.next()?)?;
    let id = parts.next()?;
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Some((kind, id.to_string()));
    }
    None
}

/// Format a single Spotify Web API item (`track`, `album`, `artist`, `playlist`, `show`, `episode`)
/// as a launcher TSV row.
fn format_item(kind: &str, i: &Value, section: &str, with_kind: bool) -> Option<String> {
    if i.is_null() {
        return None;
    }
    match kind {
        "track" => {
            let t = parse_track(i)?;
            let sub = if with_kind { format!("Song · {}", t.artists) } else { format!("{} · {}", t.artists, t.album) };
            Some(tsv_row(&[&t.uri, &t.name, &sub, &cover(&i["album"]), &t.ms.to_string(), if t.explicit { "1" } else { "" }, section]))
        }
        "episode" => {
            let t = parse_episode(i, None)?;
            let sub = if with_kind { format!("Episode · {}", t.artists) } else { t.artists.clone() };
            Some(tsv_row(&[&t.uri, &t.name, &sub, &cover(i), &t.ms.to_string(), if t.explicit { "1" } else { "" }, section]))
        }
        "album" => {
            let l = parse_link("album", i)?;
            let by = i["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            let year = i["release_date"].as_str().and_then(|d| d.get(..4)).unwrap_or("");
            let what = if i["album_type"] == "single" { "Single" } else if i["album_type"] == "compilation" { "Compilation" } else { "Album" };
            let sub = if with_kind { format!("{what} · {by}") } else { by };
            Some(tsv_row(&[&l.uri, &l.name, &sub, &cover(i), "0", "", section, "", year]))
        }
        "artist" => {
            let l = parse_link("artist", i)?;
            Some(tsv_row(&[&l.uri, &l.name, "Artist", &cover(i), "0", "", section]))
        }
        "playlist" => {
            let l = parse_link("playlist", i)?;
            let owner = i["owner"]["display_name"].as_str().unwrap_or("");
            let sub = if owner.is_empty() { "Playlist".into() } else { format!("Playlist · {owner}") };
            Some(tsv_row(&[&l.uri, &l.name, &sub, &cover(i), "0", "", section]))
        }
        "show" => {
            let l = parse_link("show", i)?;
            let pub_ = i["publisher"].as_str().unwrap_or("");
            let sub = if pub_.is_empty() { "Podcast".into() } else { format!("Podcast · {pub_}") };
            Some(tsv_row(&[&l.uri, &l.name, &sub, &cover(i), "0", "", section]))
        }
        _ => None,
    }
}

fn typed_rows(ty: &str, items: &[Value]) -> Vec<String> {
    let section = match ty {
        "track" => "Songs",
        "album" => "Albums",
        "artist" => "Artists",
        "playlist" => "Playlists",
        "show" => "Podcasts",
        _ => "Results",
    };
    items.iter().filter_map(|i| format_item(ty, i, section, false)).collect()
}

/// Of the first artist, song and album (in that order of preference on a tie), the one the
/// words name best; the song when none of them matches.
fn top_pick(q: &str, names: [Option<&str>; 3]) -> Option<usize> {
    let best = names.iter().enumerate().filter_map(|(i, n)| Some((i, match_score(q, (*n)?)))).fold(None, |b: Option<(usize, u8)>, (i, sc)| match b {
        Some((_, bs)) if bs >= sc => b,
        _ => Some((i, sc)),
    });
    match best {
        Some((i, sc)) if sc > 0 => Some(i),
        _ => names[1].is_some().then_some(1).or(names.iter().position(Option::is_some)),
    }
}

/// One search's results as the launcher lists them: the top result, three songs, an album and
/// an artist. A song or album on several releases (a deluxe edition, a single and its album) is
/// kept once, and the top result isn't repeated. Artists far less known than the best of them
/// are dropped: searching an album's name finds accounts named after it.
fn mixed_rows(q: &str, v: &Value) -> Vec<String> {
    fn items<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
        v[k]["items"].as_array().map(|a| a.iter().collect()).unwrap_or_default()
    }
    let (tracks, albums, mut artists, playlists) = (items(v, "tracks"), items(v, "albums"), items(v, "artists"), items(v, "playlists"));
    let fame = |i: &Value| i["popularity"].as_u64();
    if let Some(best) = artists.iter().filter_map(|i| fame(i)).max() {
        artists.retain(|i| fame(i).is_none_or(|p| p * 4 >= best));
    }
    let same = |i: &Value| {
        let by: Vec<String> = i["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).map(str::to_lowercase).collect()).unwrap_or_default();
        format!("{}\t{}", i["name"].as_str().unwrap_or("").trim().to_lowercase(), by.join(", "))
    };
    let mut seen = HashSet::new();
    let mut fresh = |kind: &str, i: &Value| seen.insert(format!("{kind}\t{}", same(i)));
    let name = |l: &[&Value]| l.first().and_then(|i| i["name"].as_str()).map(String::from);
    let (an, tn, aln) = (name(&artists), name(&tracks), name(&albums));
    let top = match top_pick(q, [an.as_deref(), tn.as_deref(), aln.as_deref()]) {
        Some(0) => Some(("artist", artists[0])),
        Some(1) => Some(("track", tracks[0])),
        Some(2) => Some(("album", albums[0])),
        _ => None,
    };
    if let Some((kind, i)) = top {
        fresh(kind, i);
    }
    let tracks: Vec<&Value> = tracks.into_iter().filter(|i| fresh("track", i)).collect();
    let albums: Vec<&Value> = albums.into_iter().filter(|i| fresh("album", i)).collect();
    let artists: Vec<&Value> = artists.into_iter().filter(|i| fresh("artist", i)).collect();
    let playlists: Vec<&Value> = playlists.into_iter().filter(|i| !i.is_null() && fresh("playlist", i)).collect();

    let track_row = |i: &Value, section: &str, kind: bool| {
        let t = parse_track(i)?;
        let sub = if kind { format!("Song · {}", t.artists) } else { format!("{} · {}", t.artists, t.album) };
        Some(tsv_row(&[&t.uri, &t.name, &sub, &cover(&i["album"]), &t.ms.to_string(), if t.explicit { "1" } else { "" }, section]))
    };
    // its artists, its year apart (on the right, as on an artist's page)
    let album_row = |i: &Value, section: &str, kind: bool| {
        let l = parse_link("album", i)?;
        let by = i["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let year = i["release_date"].as_str().and_then(|d| d.get(..4)).unwrap_or("");
        let what = if i["album_type"] == "single" { "Single" } else if i["album_type"] == "compilation" { "Compilation" } else { "Album" };
        let sub = if kind { format!("{what} · {by}") } else { by };
        Some(tsv_row(&[&l.uri, &l.name, &sub, &cover(i), "0", "", section, "", year]))
    };
    let artist_row = |i: &Value, section: &str| {
        let l = parse_link("artist", i)?;
        Some(tsv_row(&[&l.uri, &l.name, "Artist", &cover(i), "0", "", section]))
    };
    let playlist_row = |i: &Value, section: &str| {
        let l = parse_link("playlist", i)?;
        let owner = i["owner"]["display_name"].as_str().unwrap_or("");
        let sub = if owner.is_empty() { "Playlist".into() } else { format!("Playlist · {owner}") };
        Some(tsv_row(&[&l.uri, &l.name, &sub, &cover(i), "0", "", section]))
    };
    let mut rows = vec![];
    rows.extend(top.and_then(|(kind, i)| match kind {
        "artist" => artist_row(i, "Top result"),
        "track" => track_row(i, "Top result", true),
        _ => album_row(i, "Top result", true),
    }));
    rows.extend(tracks.iter().take(5).filter_map(|i| track_row(i, "Songs", false)));
    rows.extend(albums.iter().take(3).filter_map(|i| album_row(i, "Albums", false)));
    rows.extend(artists.iter().take(2).filter_map(|i| artist_row(i, "Artists")));
    rows.extend(playlists.iter().take(2).filter_map(|i| playlist_row(i, "Playlists")));
    rows
}

#[cfg(test)]
mod liked_tests {
    use super::*;

    #[test]
    fn liked_is_the_tenth_field() {
        let liked: HashSet<String> = ["spotify:track:a".to_string()].into();
        let rows = mark_liked(vec![tsv_row(&["spotify:track:a", "n", "s", "", "1", "", "Songs"]), tsv_row(&["spotify:album:b", "n", "s", "", "0", "", "Albums", "", "2004"])], &liked);
        assert_eq!(rows[0].split('\t').collect::<Vec<_>>().len(), 10);
        assert_eq!(rows[0].split('\t').nth(9), Some("1"));
        assert_eq!(rows[1].split('\t').nth(8), Some("2004"));
        assert_eq!(rows[1].split('\t').nth(9), Some(""));
    }

    #[test]
    fn songs_from_one_album_show_as_the_album() {
        let link = |uri: &str, sub: &str| Link { uri: uri.into(), name: uri.into(), sub: sub.into(), single: false, image: None };
        let song = |n: &str| link(&format!("spotify:track:{n}"), "Song · OneRepublic");
        let native = link("spotify:album:native", "Album · OneRepublic");
        let lone = link("spotify:album:lone", "Album · Someone");
        let recent = [song("solo"), link("spotify:playlist:p", "Playlist"), song("a"), song("b"), native.clone(), song("c"), song("x"), song("y"), song("z"), lone.clone(), song("w")];
        let mut albums: HashMap<String, Link> = ["a", "b", "c"].iter().map(|n| (format!("spotify:track:{n}"), native.clone())).collect();
        let other = link("spotify:album:other", "Album · Someone");
        albums.insert("spotify:track:x".into(), other.clone());
        albums.insert("spotify:track:y".into(), other);
        albums.insert("spotify:track:z".into(), lone); // one song, and the album itself
        albums.insert("spotify:track:w".into(), link("spotify:album:once", "Album · Someone"));
        // playing, a song goes; its album stays for the others heard from it
        let first = |now: &str| recent_links(&recent, &albums, Some(now))[0].uri.clone();
        assert_eq!(first("spotify:track:solo"), "spotify:playlist:p");
        assert_eq!(recent_links(&recent, &albums, Some("spotify:track:a")).iter().filter(|l| l.uri == "spotify:album:native").count(), 1);
        let rows = recent_rows(&recent, &albums, None);
        let firsts: Vec<_> = rows.iter().map(|r| r.split('\t').take(3).collect::<Vec<_>>()).collect();
        assert_eq!(firsts, [
            ["spotify:track:solo", "spotify:track:solo", "OneRepublic"],
            ["spotify:playlist:p", "spotify:playlist:p", "Playlist"],
            ["spotify:album:native", "spotify:album:native", "Album · OneRepublic"],
            ["spotify:album:other", "spotify:album:other", "Album · Someone"],
            ["spotify:album:lone", "spotify:album:lone", "Album · Someone"],
            ["spotify:track:w", "spotify:track:w", "OneRepublic"],
        ]);
        assert!(rows.iter().all(|r| r.split('\t').nth(6) == Some("Recent")));
    }

    #[test]
    fn parses_search_prefixes_and_spotify_links() {
        assert_eq!(parse_search_filter("@daft punk"), (Some("artist"), "daft punk"));
        assert_eq!(parse_search_filter("#chill"), (Some("playlist"), "chill"));
        assert_eq!(parse_search_filter("a:random access"), (Some("album"), "random access"));
        assert_eq!(parse_search_filter("p:huberman"), (Some("show"), "huberman"));
        assert_eq!(parse_search_filter("s:get lucky"), (Some("track"), "get lucky"));
        assert_eq!(parse_search_filter("daft punk"), (None, "daft punk"));

        assert_eq!(parse_spotify_link("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc"), Some(("track", "4cOdK2wGLETKBW3PvgPWqT".into())));
        assert_eq!(parse_spotify_link("https://open.spotify.com/intl-en/album/2noRn2Aes5aoNVsU6iWThc"), Some(("album", "2noRn2Aes5aoNVsU6iWThc".into())));
        assert_eq!(parse_spotify_link("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"), Some(("playlist", "37i9dQZF1DXcBWIGoYBM5M".into())));
        assert_eq!(parse_spotify_link("not a link"), None);
    }
}
