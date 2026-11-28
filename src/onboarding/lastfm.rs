// Onboarding's Last.fm step, optional: an API account of the user's, its key and secret (checked
// with Last.fm before they're saved), and the browser approval that gives spot a session.

use super::{Cx, term::*};
use crate::*;

const CREATE: &str = "https://www.last.fm/api/account/create";

/// Whether it scrobbles now.
pub fn step(cx: &Cx) -> Step<bool> {
    let creds = lastfm_creds();
    let on = settings::load().0.lastfm;
    if creds.is_some() && lastfm_connected() && !cx.again {
        return Ok(on);
    }
    heading(3, super::STEPS, "Last.fm");
    say(&dim("Optional. Needs Last.fm Pro from Dec 1, 2026."));
    gap();
    let (key, secret) = match creds {
        Some(_) if lastfm_connected() => {
            let keep = yes(if on { "Keep scrobbling?" } else { "Scrobble again?" }, on)?;
            if keep != on {
                settings::set("lastfm", &keep.to_string())?;
            }
            return Ok(keep);
        }
        Some(c) => c, // keys saved, never approved
        None => {
            if !yes("Scrobble to Last.fm?", false)? {
                return Ok(false);
            }
            keys(cx)?
        }
    };
    let mut w = Waiter::new("Approve spot on Last.fm in your browser");
    let r = lastfm_login(cx.rt.handle(), &cx.http, &key, &secret, &cx.redirect, &mut || w.tick());
    drop(w);
    match r {
        Ok(_) => {
            if !settings::load().0.lastfm {
                settings::set("lastfm", "true")?;
            }
            Ok(true)
        }
        Err(e) => {
            if e != "skipped" {
                carry(format!("{} Last.fm: {e}", bad("!")));
            }
            Ok(false)
        }
    }
}

/// An API account's key and secret, checked and saved.
fn keys(cx: &Cx) -> Step<(String, String)> {
    let mut cb = reqwest::Url::parse(&cx.redirect).map_err(|e| e.to_string())?;
    cb.set_path("/lastfm");
    let cb = cb.to_string();
    let copied = if copy(&cb) { dim("  copied") } else { String::new() };
    gap();
    say(&format!(
        "{}  Create an API account, any name\n\
         {}  Callback URL  {}{copied}\n\
         {}  Submit",
        accent("1"), accent("2"), bold(&cb), accent("3"),
    ));
    gap();
    if remote() || { enter("open Last.fm")?; !browse(CREATE) } {
        say(&accent(CREATE));
    }
    gap();
    let mut err = None;
    loop {
        let key = hex("API key", err.take())?;
        let secret = hex("Secret", None)?;
        // a signed call that needs no login: says whether both are right
        let wrong = match cx.rt.block_on(lastfm_call(&cx.http, &key, &secret, "auth.getToken", vec![])) {
            Ok(_) | Err((0, _)) => None, // offline: can't tell, keep them
            Err((10, _)) => Some("invalid API key".to_string()),
            Err((13, _)) => Some("wrong secret for that key".to_string()),
            Err((_, e)) => Some(e),
        };
        if wrong.is_some() {
            // both prompts again, in place
            print!("\x1b[2A\r\x1b[J");
            err = wrong;
            continue;
        }
        fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
        save_refresh(&config_dir().join("lastfm"), &format!("{key}\n{secret}\n"));
        gap();
        return Ok((key, secret));
    }
}

fn hex(label: &str, err: Option<String>) -> Step<String> {
    ask_until(label, None, err, |v| if hex32(v) { Ok(v.to_string()) } else { Err(format!("invalid {}", label.to_lowercase())) })
}
