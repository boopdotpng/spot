// ~/.config/spot/config.toml, all of it optional. Read once, when the player starts. Anything
// wrong with it is reported and that setting keeps its default: a typo shouldn't stop the music.
// Onboarding writes it with every setting commented out, so the defaults stay spot's to change.

use crate::*;
use toml::{Table, Value};

const TEMPLATE: &str = "\
# spot's settings; uncomment to change one. These are the defaults.
# Restart the player after a change: spot quit, then start it again.
# Every key: https://github.com/boopdotpng/spot/blob/master/docs/config.md

# quality = 320         # 96, 160 or 320 kbps
# cache_gb = 1.5        # all spot keeps on disk: songs, covers, lists; 0 keeps no songs
# normalize = true      # play every song at about the same loudness
# crossfade = 0         # blend the end of a song into the next, 0 to 12 seconds; 0 is off
# lastfm = true         # scrobble to Last.fm, once `spot setup` has connected it; false never calls it
# autoplay = true       # when a list runs out, carry on with the last song's radio
# connect = true        # show up in your other Spotify apps' device lists (Spotify Connect)
# device_name = \"spot\" # what they call it
# fps = 30              # how smoothly the TUI moves to the music, 1 to 60; 0 holds it still
# menubar = true        # show what's playing in the macOS menu bar (Spot Launcher)

# Your own colors for the TUI: change a built-in theme, or add one to ctrl+t.
# [themes.moss.dark]
# accent = \"#88cc55\"
";

pub struct Settings {
    pub client_id: Option<String>, // your Spotify app's; onboarding saves it here
    pub quality: u16, // kbps: 96, 160 or 320
    pub cache_gb: f64, // the whole cache on disk, songs filling what the rest leaves; 0 = no songs
    pub normalize: bool, // Spotify's loudness data evens out songs
    pub crossfade: u8, // seconds to blend the end of a song into the next, 0 to 12; 0 = off
    pub lastfm: bool, // false: Last.fm is never called, even with keys saved
    pub autoplay: bool, // a list that runs out carries on with its last song's radio
    pub connect: bool, // a Spotify Connect device the other apps can play on and control
    pub device_name: String, // what they call it
    pub fps: u32, // frames a second while the TUI moves to the music; 0 = it doesn't
    pub menubar: bool, // show what's playing in the macOS menu bar (Spot Launcher)
    pub themes: Vec<Family>, // added to the built-in ones, or replacing them by name
}

impl Default for Settings {
    fn default() -> Self {
        Settings { client_id: None, quality: 320, cache_gb: 1.5, normalize: true, crossfade: 0, lastfm: true, autoplay: true, connect: true, device_name: "spot".into(), fps: 30, menubar: true, themes: vec![] }
    }
}

/// The settings, and what was wrong with the file.
pub fn load() -> (Settings, Vec<String>) {
    match fs::read_to_string(path()) {
        Ok(text) => parse(&text),
        Err(_) => Default::default(),
    }
}

fn path() -> PathBuf {
    config_dir().join("config.toml")
}

/// The commented-out file, if there isn't one. Never touches one that's there.
pub fn write_template() {
    let _ = fs::create_dir_all(config_dir());
    let new = fs::OpenOptions::new().write(true).create_new(true).open(path());
    if let Ok(mut f) = new {
        use std::io::Write;
        let _ = f.write_all(TEMPLATE.as_bytes());
    }
}

/// Set a top-level key (`value` as TOML, e.g. `"\"abc\""` or `160`), keeping the rest of the file.
pub fn set(key: &str, value: &str) -> Result<PathBuf, String> {
    let text = fs::read_to_string(path()).unwrap_or_else(|_| TEMPLATE.into());
    fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    fs::write(path(), with_setting(&text, key, value)).map_err(|e| e.to_string())?;
    Ok(path())
}

/// The file with `key = value`: in place of the key's line (or its commented-out template line),
/// else at the top. Only above the first [section]: below one it'd belong to that.
fn with_setting(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let names = |l: &str, k: &str| l.strip_prefix(k).is_some_and(|r| r.trim_start().starts_with('='));
    let top = text.lines().take_while(|l| !l.trim_start().starts_with('['));
    let at = top.clone().position(|l| names(l.trim(), key))
        .or_else(|| top.clone().position(|l| l.trim().strip_prefix('#').is_some_and(|c| names(c.trim(), key))));
    match at {
        Some(i) => text.lines().enumerate().map(|(j, l)| format!("{}\n", if i == j { &line } else { l })).collect(),
        None if text.trim().is_empty() || text.starts_with('#') => format!("{line}\n\n{text}"),
        None => format!("{line}\n{text}"),
    }
}

fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut s = Settings::default();
    let mut bad = vec![];
    let table = match text.parse::<Table>() {
        Ok(t) => t,
        Err(e) => return (s, vec![format!("config.toml: {}", e.message())]),
    };
    for (key, v) in &table {
        match (key.as_str(), v) {
            ("client_id", Value::String(id)) if !id.trim().is_empty() => s.client_id = Some(id.trim().into()),
            ("client_id", _) => bad.push("client_id: your Spotify app's client id, in quotes".into()),
            ("quality", Value::Integer(q @ (96 | 160 | 320))) => s.quality = *q as u16,
            ("quality", _) => bad.push("quality: 96, 160 or 320".into()),
            // audio_cache_gb: its name from when it counted only the songs
            ("cache_gb" | "audio_cache_gb", v) => match v.as_float().or(v.as_integer().map(|i| i as f64)) {
                Some(x) if x >= 0.0 && x.is_finite() => s.cache_gb = x,
                _ => bad.push(format!("{key}: a number, 0 or above")),
            },
            ("normalize", Value::Boolean(b)) => s.normalize = *b,
            ("normalize", _) => bad.push("normalize: true or false".into()),
            ("crossfade", Value::Integer(n @ 0..=12)) => s.crossfade = *n as u8,
            ("crossfade", _) => bad.push("crossfade: 0 to 12".into()),
            ("lastfm", Value::Boolean(b)) => s.lastfm = *b,
            ("lastfm", _) => bad.push("lastfm: true or false".into()),
            ("autoplay", Value::Boolean(b)) => s.autoplay = *b,
            ("autoplay", _) => bad.push("autoplay: true or false".into()),
            ("connect", Value::Boolean(b)) => s.connect = *b,
            ("connect", _) => bad.push("connect: true or false".into()),
            ("device_name", Value::String(n)) if !n.trim().is_empty() => s.device_name = n.trim().into(),
            ("device_name", _) => bad.push("device_name: a name, in quotes".into()),
            ("fps", Value::Integer(n @ 0..=60)) => s.fps = *n as u32,
            ("fps", _) => bad.push("fps: 0 to 60".into()),
            ("menubar", Value::Boolean(b)) => s.menubar = *b,
            ("menubar", _) => bad.push("menubar: true or false".into()),
            ("themes", Value::Table(themes)) => {
                for (name, t) in themes {
                    match t {
                        Value::Table(t) => s.themes.push(custom_theme(name, t, &mut bad)),
                        _ => bad.push(format!("themes.{name}: not a table")),
                    }
                }
            }
            _ => bad.push(format!("unknown setting {key}")),
        }
    }
    bad.iter_mut().filter(|b| !b.starts_with("config.toml")).for_each(|b| *b = format!("config.toml: {b}"));
    (s, bad)
}

/// A theme's colors over the built-in of that name, or desert's for a new one. A new theme with
/// no `light` uses its dark colors for both.
fn custom_theme(name: &str, t: &Table, bad: &mut Vec<String>) -> Family {
    let builtin = FAMILIES.iter().find(|f| f.0 == name);
    let base = builtin.unwrap_or(&FAMILIES[0]);
    let (mut dark, mut light) = (base.1, base.2);
    for (key, v) in t {
        match (key.as_str(), v) {
            ("dark", Value::Table(c)) => colors(name, key, c, &mut dark, bad),
            ("light", Value::Table(c)) => colors(name, key, c, &mut light, bad),
            _ => bad.push(format!("themes.{name}: expected [themes.{name}.dark] or .light, not {key}")),
        }
    }
    if builtin.is_none() && !t.contains_key("light") {
        light = dark;
    }
    (name.to_string(), dark, light)
}

fn colors(name: &str, mode: &str, t: &Table, palette: &mut [u32; 10], bad: &mut Vec<String>) {
    for (key, v) in t {
        let Some(i) = COLOR_NAMES.iter().position(|c| c == key) else {
            bad.push(format!("themes.{name}.{mode}: unknown color {key}"));
            continue;
        };
        match v.as_str().and_then(hex) {
            Some(c) => palette[i] = c,
            None => bad.push(format!("themes.{name}.{mode}.{key}: a color like \"#d0924a\"")),
        }
    }
}

fn hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    if h.len() == 6 { u32::from_str_radix(h, 16).ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_the_defaults() {
        let (s, bad) = parse(TEMPLATE);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(s.quality, 320);
        // uncommented, it says what the defaults really are, and every key is a real one
        let on: String = TEMPLATE.lines().map(|l| format!("{}\n", l.strip_prefix("# ").filter(|l| l.contains(" = ") || l.starts_with('[')).unwrap_or(""))).collect();
        let (s, bad) = parse(&on);
        let d = Settings::default();
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!((s.quality, s.cache_gb), (d.quality, d.cache_gb));
        assert_eq!(s.normalize, d.normalize);
        assert_eq!(s.crossfade, d.crossfade);
        assert_eq!(s.lastfm, d.lastfm);
        assert_eq!(s.menubar, d.menubar);
        assert_eq!(s.themes.len(), 1);
    }

    #[test]
    fn client_id_lands_above_any_section() {
        let (s, bad) = parse(&with_setting("quality = 160\n[themes.mine.dark]\nerr = \"#ff0000\"\n", "client_id", "\"abc123\""));
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(s.client_id.as_deref(), Some("abc123"));
        assert_eq!(s.quality, 160);
    }

    #[test]
    fn a_setting_replaces_its_line_or_its_template_line() {
        let t = with_setting(TEMPLATE, "quality", "160");
        assert!(t.contains("\nquality = 160\n") && !t.contains("# quality"), "{t}");
        assert_eq!(parse(&t).0.quality, 160);
        let t = with_setting(&t, "quality", "96");
        assert_eq!(t.matches("quality").count(), 1);
        assert_eq!(parse(&t).0.quality, 96);
        // a key in a section isn't the top-level one
        let t = with_setting("[themes.x.dark]\nnormalize = 1\n", "normalize", "false");
        assert!(t.starts_with("normalize = false\n"), "{t}");
    }

    #[test]
    fn empty_is_the_defaults() {
        let (s, bad) = parse("");
        assert!(bad.is_empty());
        assert_eq!((s.quality, s.cache_gb), (320, 1.5));
    }

    #[test]
    fn reads_settings() {
        let (s, bad) = parse("quality = 160\nnormalize = false\n");
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!((s.quality, s.normalize), (160, false));
        assert_eq!(parse("cache_gb = 0").0.cache_gb, 0.0);
        assert_eq!(parse("cache_gb = 2.5").0.cache_gb, 2.5);
        assert_eq!(parse("audio_cache_gb = 2").0.cache_gb, 2.0);
        assert_eq!(parse("cache_gb = -1").1.len(), 1);
    }

    #[test]
    fn bad_values_keep_defaults_and_say_so() {
        let (s, bad) = parse("quality = 128\nnormalize = 1\naudio_cache_gb = -1\nnope = 1\n");
        assert_eq!((s.quality, s.normalize, s.cache_gb), (320, true, 1.5));
        assert_eq!(bad.len(), 4, "{bad:?}");
        let (s, bad) = parse("this isn't toml");
        assert_eq!(s.quality, 320);
        assert_eq!(bad.len(), 1);
    }

    #[test]
    fn normalize() {
        assert!(Settings::default().normalize);
        assert!(!parse("normalize = false").0.normalize);
        assert!(!parse("lastfm = false").0.lastfm);
        assert_eq!(parse("lastfm = \"off\"").1.len(), 1);
        assert_eq!(parse("normalize = 1").1.len(), 1);
    }

    #[test]
    fn crossfade() {
        assert_eq!(Settings::default().crossfade, 0);
        for n in 0..=12 {
            let (s, bad) = parse(&format!("crossfade = {n}"));
            assert!(bad.is_empty(), "{n}: {bad:?}");
            assert_eq!(s.crossfade, n);
        }
        for bad in ["crossfade = -1", "crossfade = 13", "crossfade = 5.5", "crossfade = \"5\""] {
            let (s, errs) = parse(bad);
            assert_eq!(s.crossfade, 0, "{bad}");
            assert_eq!(errs.len(), 1, "{bad}: {errs:?}");
        }
    }

    #[test]
    fn a_theme_overrides_only_what_it_names() {
        let (s, bad) = parse("[themes.moss.dark]\naccent = \"#112233\"\n");
        assert!(bad.is_empty(), "{bad:?}");
        let moss = FAMILIES.iter().find(|f| f.0 == "moss").unwrap();
        let (name, dark, light) = &s.themes[0];
        assert_eq!(name, "moss");
        assert_eq!(dark[0], 0x112233);
        assert_eq!(dark[1..], moss.1[1..]);
        assert_eq!(*light, moss.2);
    }

    #[test]
    fn a_new_theme_without_light_uses_dark() {
        let (s, _) = parse("[themes.mine.dark]\nerr = \"#ff0000\"\n");
        let (_, dark, light) = &s.themes[0];
        assert_eq!(dark[9], 0xff0000);
        assert_eq!(dark, light);
    }

    #[test]
    fn bad_colors_are_reported() {
        let (s, bad) = parse("[themes.mine.dark]\naccent = \"red\"\nfoo = \"#000000\"\n");
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert_eq!(s.themes[0].1[0], FAMILIES[0].1[0]);
    }

    #[test]
    fn config_themes_join_the_built_in_ones() {
        let (s, _) = parse("[themes.mine.dark]\n[themes.moss.dark]\naccent = \"#112233\"\n");
        let all = merged(s.themes);
        assert_eq!(all.len(), FAMILIES.len() + 1);
        assert_eq!(all.iter().find(|f| f.0 == "moss").unwrap().1[0], 0x112233);
        assert_eq!(all.last().unwrap().0, "mine");
    }
}
