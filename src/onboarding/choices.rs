// Onboarding's last step: a few settings, each defaulting to what's set now. Only a change is
// written to config.toml, so settings left alone keep following spot's defaults.

use super::{set_if_changed, term::*};
use crate::*;

const SKILL: &str = include_str!("../../docs/skills/spot/SKILL.md");

/// What was picked, for the summary.
pub fn step() -> Step<String> {
    heading(4, super::STEPS, "Settings");
    say(&dim("↵ keeps the default"));
    gap();
    let (now, _) = settings::load();

    let qualities = [320u16, 160, 96];
    let q = pick(
        "Audio quality",
        &["320 kbps".into(), "160 kbps".into(), "96 kbps".into()],
        qualities.iter().position(|&q| q == now.quality).unwrap_or(0),
    )?;
    let quality = qualities[q];
    set_if_changed("quality", quality, now.quality)?;
    gap();

    let normalize = yes("Even out loudness?", now.normalize)?;
    set_if_changed("normalize", normalize, now.normalize)?;
    gap();

    let crossfade = ask_until("Crossfade, seconds (0–12)", Some(&now.crossfade.to_string()), None, |a| match a.trim_end_matches(['s', 'S', ' ']).parse::<u8>() {
        Ok(n) if n <= 12 => Ok(n),
        _ => Err("0 to 12".into()),
    })?;
    set_if_changed("crossfade", crossfade, now.crossfade)?;
    gap();

    let gb = ask_until("Cache size, GB", Some(&gb_text(now.cache_gb)), None, |a| match a.trim_end_matches(['g', 'G', 'b', 'B', ' ']).parse::<f64>() {
        Ok(x) if x >= 0.0 && x.is_finite() => Ok(x),
        _ => Err("a number, like 1.5".into()),
    })?;
    // compared as numbers: the text is rounded
    if gb != now.cache_gb {
        settings::set("cache_gb", &gb_text(gb))?;
    }
    gap();

    let connect = yes("Show spot in your other Spotify apps (Spotify Connect)?", now.connect)?;
    set_if_changed("connect", connect, now.connect)?;
    let mut name = now.device_name.clone();
    if connect {
        name = ask_until("Device name", Some(&now.device_name), None, |a| match a.trim() {
            "" => Err("a name, like spot".into()),
            n => Ok(n.to_string()),
        })?;
        set_if_changed("device_name", toml_string(&name), toml_string(&now.device_name))?;
    }
    gap();

    let theme = theme(now.themes)?;
    let mut picked = vec![format!("{quality} kbps"), format!("{} GB cache", gb_text(gb)), theme];
    if normalize {
        picked.insert(1, "even loudness".into());
    }
    if crossfade > 0 {
        picked.push(format!("{crossfade}s crossfade"));
    }
    if connect {
        picked.push(format!("Connect as “{name}”"));
    }

    if launcher()? == Some(true) {
        picked.push("⌥Space launcher".into());
        let menubar = yes("Show what's playing in the menu bar?", now.menubar)?;
        set_if_changed("menubar", menubar, now.menubar)?;
        if !menubar {
            picked.push("menu bar off".into());
        }
    }

    let claude = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude");
    let skill = claude.join("skills/spot/SKILL.md");
    if claude.is_dir() && fs::read_to_string(&skill).ok().as_deref() != Some(SKILL) {
        gap();
        if yes(if skill.exists() { "Update the Claude Code skill?" } else { "Install the Claude Code skill?" }, true)? {
            fs::create_dir_all(skill.parent().unwrap()).and_then(|_| fs::write(&skill, SKILL)).map_err(|e| e.to_string())?;
            picked.push("Claude skill".into());
        }
    }
    Ok(picked.join(" · "))
}

/// The ⌥Space launcher, if it's installed (by install.sh or Homebrew): on (running, and starting
/// at login) or off. None without it.
fn launcher() -> Step<Option<bool>> {
    use std::process::{Command, Stdio};
    // install.sh puts it in ~/Applications, the Homebrew cask in /Applications
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications/Spot Launcher.app");
    let Some(app) = [home, PathBuf::from("/Applications/Spot Launcher.app")].into_iter().find(|a| a.exists()) else {
        return Ok(None);
    };
    let up = || Command::new("pgrep").args(["-x", "SpotLauncher"]).stdout(Stdio::null()).status().is_ok_and(|s| s.success());
    let on = up();
    gap();
    let want = yes(&format!("{} launcher?", accent("⌥Space")), on)?;
    if want && !on {
        let _ = Command::new("open").arg("-g").arg(&app).status();
    } else if !want && on {
        // the app has to take itself out of the login items: --disable does that, and quits
        let _ = Command::new("pkill").args(["-x", "SpotLauncher"]).status();
        cli::wait_for(2, || !up());
        let _ = Command::new("open").arg("-g").arg(&app).args(["--args", "--disable"]).status();
    }
    Ok(Some(want))
}

/// `s` as a TOML string, quoted.
fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn gb_text(gb: f64) -> String {
    let s = format!("{gb:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The theme's colors, side by side, to pick from. Saved where ctrl+t saves it.
fn theme(custom: Vec<Family>) -> Step<String> {
    let all = merged(custom);
    let now = fs::read_to_string(cache_dir().join("theme")).unwrap_or_default();
    let cur = all.iter().position(|f| f.0 == now.trim()).unwrap_or(0);
    let light = LIGHT.load(std::sync::atomic::Ordering::Relaxed);
    let width = all.iter().map(|f| f.0.len()).max().unwrap_or(0);
    let rows: Vec<String> = all
        .iter()
        .map(|(name, dark, lite)| {
            let p = if light { lite } else { dark };
            // accent, accent2, gold, pink, text: what the TUI shows most of
            format!("{name:<width$}  {}", swatch(&[p[0], faded(p[0]), p[1], p[7], p[8], p[4]]))
        })
        .collect();
    let i = pick("Theme", &rows, cur)?;
    if i != cur || now.trim().is_empty() {
        let _ = fs::create_dir_all(cache_dir());
        let _ = fs::write(cache_dir().join("theme"), &all[i].0);
    }
    Ok(all[i].0.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_back_from_toml_as_typed() {
        for name in ["spot", "Anu's \"Mac\"", r"back\slash", "tab\there", "café ♪"] {
            let t: toml::Table = format!("device_name = {}", toml_string(name)).parse().unwrap();
            assert_eq!(t["device_name"].as_str(), Some(name));
        }
    }
}
