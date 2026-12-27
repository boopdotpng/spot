// A song's lyrics, timed line by line where Spotify has the times, from the service its own apps
// use (through librespot). Kept in the cache under `lyrics`, a file per song, which also remembers
// the songs that have none, for a while.

use crate::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    /// The lines have times. Otherwise each is at 0, and an empty one is a gap between verses.
    pub synced: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    /// When it starts being sung.
    pub ms: u64,
    /// Empty while nothing is: an instrumental part, or the end.
    pub words: String,
}

/// How long an instrumental part has to be to count: in a shorter one the line before stays up,
/// rather than the screen going blank for a breath.
const GAP_MS: u64 = 4000;

/// How long a song without lyrics is taken to have none, before asking again.
const NONE_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

impl Lyrics {
    /// The line being sung, or the instrumental part (its words are empty). None before the first,
    /// and when they aren't timed.
    pub fn at(&self, ms: u64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines.partition_point(|l| l.ms <= ms).checked_sub(1)
    }

    /// Lines as they came, put in order, with the instrumental parts worth showing.
    fn new(synced: bool, mut raw: Vec<LyricLine>) -> Option<Lyrics> {
        for l in &mut raw {
            let words = l.words.split_whitespace().collect::<Vec<_>>().join(" ");
            // Spotify marks a part without words with a note, or an empty line
            l.words = if words.chars().all(|c| "♪♫♩♬ ".contains(c)) { String::new() } else { words };
            if !synced {
                l.ms = 0;
            }
        }
        if synced {
            raw.sort_by_key(|l| l.ms); // stable: lines at the same time keep their order
        }
        let mut lines: Vec<LyricLine> = Vec::with_capacity(raw.len());
        for (i, l) in raw.iter().enumerate() {
            if l.words.is_empty() {
                let next = raw[i..].iter().find(|n| !n.words.is_empty());
                let after_gap = lines.last().is_some_and(|p| p.words.is_empty());
                let keep = match next {
                    Some(n) if synced => n.ms - l.ms >= GAP_MS,
                    Some(_) => !lines.is_empty(),
                    None => synced, // the last line has been sung
                };
                if after_gap || !keep {
                    continue;
                }
            }
            lines.push(l.clone());
        }
        lines.iter().any(|l| !l.words.is_empty()).then_some(Lyrics { synced, lines })
    }
}

/// Spotify's reply. None if there are no words in it.
fn parse(json: &[u8]) -> Result<Option<Lyrics>, String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| format!("lyrics: {e}"))?;
    let Some(lines) = v["lyrics"]["lines"].as_array() else { return Ok(None) };
    let raw: Vec<LyricLine> = lines
        .iter()
        .filter_map(|l| {
            let ms = &l["startTimeMs"]; // a number, but sent as a string
            let ms = ms.as_u64().or_else(|| ms.as_str()?.parse().ok()).unwrap_or(0);
            Some(LyricLine { ms, words: l["words"].as_str()?.into() })
        })
        .collect();
    // said to be timed, but every line at 0, is no use as such
    let synced = v["lyrics"]["syncType"].as_str() != Some("UNSYNCED") && raw.iter().any(|l| l.ms > 0);
    Ok(Lyrics::new(synced, raw))
}

fn lyrics_path(uri: &str) -> PathBuf {
    cache_dir().join("lyrics").join(uri_key(uri))
}

/// As kept: `synced`, `unsynced` or `none`, then a line's ms and words to a line.
fn to_text(l: Option<&Lyrics>) -> String {
    let Some(l) = l else { return "none\n".into() };
    let mut s = String::from(if l.synced { "synced\n" } else { "unsynced\n" });
    for l in &l.lines {
        s += &format!("{}\t{}\n", l.ms, clean(&l.words));
    }
    s
}

/// None if it isn't something `to_text` wrote.
fn from_text(s: &str) -> Option<Option<Lyrics>> {
    let mut lines = s.lines();
    let synced = match lines.next()? {
        "none" => return Some(None),
        "synced" => true,
        "unsynced" => false,
        _ => return None,
    };
    let lines = lines
        .map(|l| {
            let (ms, words) = l.split_once('\t')?;
            Some(LyricLine { ms: ms.parse().ok()?, words: words.into() })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Some(Lyrics { synced, lines }))
}

fn read_cached(path: &std::path::Path) -> Option<Option<Lyrics>> {
    let kept = from_text(&fs::read_to_string(path).ok()?)?;
    if kept.is_none() {
        let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
        if age > NONE_FOR {
            return None;
        }
    }
    Some(kept)
}

/// A song's lyrics if they've been fetched before, for the demo, which has no network.
pub fn kept(uri: &str) -> Option<Lyrics> {
    read_cached(&lyrics_path(uri)).flatten()
}

/// A song's lyrics. Ok(None) if it has none (podcasts and local files never do). An error is
/// only worth a line in the log: the song plays on without them.
pub async fn fetch(sess: Sess, uri: &str) -> Result<Option<Lyrics>, String> {
    let Some(id) = uri.strip_prefix("spotify:track:") else { return Ok(None) };
    let path = lyrics_path(uri);
    if let Some(kept) = read_cached(&path) {
        return Ok(kept);
    }
    let id = librespot_core::SpotifyId::from_base62(id).map_err(|e| format!("lyrics: {e}"))?;
    let session = ready(sess).await?;
    let lyrics = match session.spclient().get_lyrics(&id).await {
        Ok(json) => parse(&json)?,
        Err(e) if e.kind == librespot_core::error::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("lyrics: {e}")),
    };
    write_atomic(&path, &to_text(lyrics.as_ref()));
    Ok(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    // the words here are made up
    const SYNCED: &str = r#"{"lyrics":{"syncType":"LINE_SYNCED","lines":[
        {"startTimeMs":"960","words":"Kettle on the windowsill","syllables":[]},
        {"startTimeMs":"4200","words":""},
        {"startTimeMs":"5000","words":" Counting\tspoons "},
        {"startTimeMs":"9000","words":"♪"},
        {"startTimeMs":"9500","words":"♪ ♪"},
        {"startTimeMs":"20000","words":"Nobody told the toaster"},
        {"startTimeMs":"24000","words":""}]},"colors":{},"hasVocalRemoval":false}"#;

    fn lyrics(json: &str) -> Lyrics {
        parse(json.as_bytes()).unwrap().unwrap()
    }

    #[test]
    fn short_gaps_go_and_long_ones_are_empty_lines() {
        let l = lyrics(SYNCED);
        let lines: Vec<_> = l.lines.iter().map(|l| (l.ms, &*l.words)).collect();
        assert_eq!(lines, [(960, "Kettle on the windowsill"), (5000, "Counting spoons"), (9000, ""), (20000, "Nobody told the toaster"), (24000, "")]);
        assert!(l.synced);
    }

    /// Asks Spotify itself, with this Mac's saved login (read only) and a device id of its own,
    /// so a running player is left alone. It says how it went, not the words:
    /// `SPOT_LYRICS="spotify:track:… …" cargo test live_lyrics -- --ignored --nocapture`,
    /// with XDG_CACHE_HOME somewhere empty to skip what's been kept.
    #[tokio::test]
    #[ignore]
    async fn live_lyrics() {
        let login = PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/spot");
        let creds = Cache::new(Some(login), None, None, None).unwrap().credentials().expect("a saved login");
        let session = Session::new(SessionConfig { device_id: format!("{:032x}", rand::random::<u128>()), ..Default::default() }, None);
        session.connect(creds, false).await.unwrap();
        let (_keep, sess) = tokio::sync::watch::channel(Some(session.clone()));
        for uri in std::env::var("SPOT_LYRICS").unwrap().split_whitespace() {
            let start = Instant::now();
            let r = fetch(sess.clone(), uri).await;
            let took = start.elapsed().as_millis();
            match r {
                Ok(Some(l)) => println!("{uri}: {} lines, synced {}, {}..{} ms, line at 1:00 {:?} ({took} ms)", l.lines.len(), l.synced, l.lines[0].ms, l.lines[l.lines.len() - 1].ms, l.at(60_000)),
                Ok(None) => println!("{uri}: none ({took} ms)"),
                Err(e) => println!("{uri}: ERROR {e} ({took} ms)"),
            }
        }
        session.shutdown();
    }

    #[test]
    fn the_line_being_sung() {
        let l = lyrics(SYNCED);
        let at = [0, 959, 960, 4999, 5000, 9000, 19_999, 20_000, u64::MAX].map(|ms| l.at(ms));
        assert_eq!(at, [None, None, Some(0), Some(0), Some(1), Some(2), Some(2), Some(3), Some(4)]);
        assert_eq!(Lyrics::default().at(5), None);
    }

    #[test]
    fn untimed_lyrics() {
        let l = lyrics(
            r#"{"lyrics":{"syncType":"UNSYNCED","lines":[{"startTimeMs":"0","words":""},{"startTimeMs":"0","words":"Moss"},
            {"startTimeMs":"0","words":""},{"startTimeMs":"0","words":""},{"startTimeMs":"0","words":"Fern"},{"startTimeMs":"0","words":""}]}}"#,
        );
        assert_eq!((l.synced, l.at(9999)), (false, None));
        assert_eq!(l.lines.iter().map(|l| &*l.words).collect::<Vec<_>>(), ["Moss", "", "Fern"]);
        // called timed, but with no times
        assert!(!lyrics(r#"{"lyrics":{"syncType":"LINE_SYNCED","lines":[{"startTimeMs":"0","words":"Moss"}]}}"#).synced);
    }

    #[test]
    fn numbers_and_disorder_are_fine() {
        let l = lyrics(r#"{"lyrics":{"syncType":"LINE_SYNCED","lines":[{"startTimeMs":700,"words":"two"},{"startTimeMs":"300","words":"one"},{"words":null}]}}"#);
        assert_eq!(l.lines.iter().map(|l| (l.ms, &*l.words)).collect::<Vec<_>>(), [(300, "one"), (700, "two")]);
    }

    #[test]
    fn no_words_is_no_lyrics() {
        for json in ["{}", r#"{"lyrics":{"lines":[]}}"#, r#"{"lyrics":{"syncType":"LINE_SYNCED","lines":[{"startTimeMs":"9","words":"♪"}]}}"#] {
            assert_eq!(parse(json.as_bytes()), Ok(None));
        }
        assert!(parse(b"<html>").is_err());
    }

    #[test]
    fn kept_as_it_was() {
        let l = lyrics(SYNCED);
        assert_eq!(from_text(&to_text(Some(&l))), Some(Some(l)));
        assert_eq!(from_text(&to_text(None)), Some(None));
        assert_eq!(from_text(""), None);
        assert_eq!(from_text("synced\nhalf a li"), None);
    }

    #[test]
    fn having_none_is_forgotten_after_a_week() {
        let path = std::env::temp_dir().join(format!("spot-lyrics-{}", std::process::id()));
        fs::write(&path, to_text(None)).unwrap();
        assert_eq!(read_cached(&path), Some(None));
        let old = std::time::SystemTime::now() - NONE_FOR - Duration::from_secs(60);
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        assert_eq!(read_cached(&path), None);
        fs::write(&path, to_text(Some(&lyrics(SYNCED)))).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        assert!(read_cached(&path).is_some());
        fs::remove_file(&path).unwrap();
    }
}
