// Onboarding's Spotify steps: the user's own app (its client id), logging in to it, the audio
// session's approval, and a first song once audio works.

use super::{Cx, term::*};
use crate::*;

const DASHBOARD: &str = "https://developer.spotify.com/dashboard/create";
/// What plays once the audio session is approved: Frieren's main theme.
const SAMPLE: &str = "track:\"Journey of a Lifetime\" artist:\"Evan Call\"";

/// The client id, and whether it's a new one (so the saved login is for another app).
pub fn app(cx: &Cx) -> Step<(String, bool)> {
    if let Ok(id) = std::env::var("SPOT_CLIENT_ID") {
        return Ok((id, false));
    }
    let saved = settings::load().0.client_id;
    let keep = saved.as_ref().filter(|_| !cx.redo_app);
    if let Some(id) = keep.filter(|_| !cx.again) {
        return Ok((id.clone(), false));
    }
    heading(1, super::STEPS, "Spotify app");
    if let Some(id) = keep {
        if yes(&format!("Keep app {}?", accent(&short(id))), true)? {
            return Ok((id.clone(), false));
        }
    }
    if !cx.again {
        say(&dim("Needs Spotify Premium. ctrl+c to exit."));
        gap();
    }
    let copied = if copy(&cx.redirect) { dim("  copied") } else { String::new() };
    say(&format!(
        "{}  Create an app, any name\n\
         {}  Redirect URI  {}{copied}\n\
         {}  Tick Web API, Save\n\
         {}  Copy the Client ID",
        accent("1"), accent("2"), bold(&cx.redirect), accent("3"), accent("4"),
    ));
    gap();
    if remote() || { enter("open the dashboard")?; !browse(DASHBOARD) } {
        say(&accent(DASHBOARD));
    }
    gap();
    let id = ask_until("Client ID", None, None, |id| if hex32(id) { Ok(id.to_string()) } else { Err("invalid client id".into()) })?;
    settings::set("client_id", &format!("\"{id}\""))?;
    Ok((id.clone(), saved.as_ref() != Some(&id)))
}

fn short(id: &str) -> String {
    format!("{}…", &id[..id.len().min(8)])
}

/// Logged in to the user's app (the Web API) and approved for audio. Err("change app") goes back
/// to step 1.
pub fn login(cx: &mut Cx, id: &str, new_app: bool) -> Step<()> {
    let refresh = cache_dir().join("refresh_token");
    let has_login = refresh.exists() && !new_app;
    let has_audio = cx.cache.credentials().is_some();
    if has_login && has_audio && !cx.again {
        return Ok(());
    }
    heading(2, super::STEPS, "Log in");
    let relogin = has_login && cx.again && yes("Log in again?", false)?;
    if !has_login || relogin {
        loop {
            let oauth = oauth_client(id, &cx.redirect, SCOPES.to_vec())?;
            let redirect = cx.redirect.clone();
            match cx.wait("Log in to Spotify in your browser", async move { browser_login(Arc::new(oauth), &redirect).await }) {
                Some(Ok(t)) => {
                    if !t.refresh_token.is_empty() {
                        save_refresh(&refresh, &t.refresh_token);
                    }
                    cx.token = Some(t.access_token);
                    break;
                }
                Some(Err(e)) => warn(&e),
                None => say(&dim("INVALID_CLIENT: wrong Client ID. Redirect error: check the URI.")),
            }
            if !yes("Retry? (n: change Client ID)", true)? {
                return Err("change app".into());
            }
        }
        account(cx)?;
    }
    if has_audio && !relogin {
        return Ok(());
    }
    loop {
        let cache = cx.cache.clone();
        match cx.wait("Approve audio in your browser", async move { approve_session(&cache).await }) {
            Some(Ok(s)) => {
                cx.session = Some(s);
                return Ok(());
            }
            Some(Err(e)) => warn(&e),
            None => {}
        }
        if !yes("Retry?", true)? {
            return Err("setup stopped".into());
        }
    }
}

/// Who logged in, and whether they can stream (Premium).
fn account(cx: &mut Cx) -> Step<()> {
    let Some(tok) = cx.token.clone() else { return Ok(()) };
    let me = match cx.rt.block_on(get(cx.http.get(format!("{API}/me")).bearer_auth(&tok))) {
        Ok(me) => me,
        Err(e) if e.starts_with("403") => {
            warn("This account can't use the app: add it under User Management on the app's page");
            return Ok(());
        }
        Err(e) => {
            log::warn!("onboarding /me: {e}");
            return Ok(());
        }
    };
    let name = me["display_name"].as_str().or(me["id"].as_str()).unwrap_or("you").to_string();
    cx.who = Some(name.clone());
    let name = name.as_str();
    match me["product"].as_str() {
        Some("premium") | None => ok(&format!("{} {}", bold(name), dim("· Premium"))),
        Some(other) => {
            warn(&format!("{} is on Spotify {other}; spot needs Premium", bold(name)));
            if !yes("Continue anyway?", false)? {
                return Err("spot needs Spotify Premium".into());
            }
        }
    }
    Ok(())
}

/// Frieren's theme, playing through the rest of setup: proof the sound works.
pub struct Sample {
    pub player: Arc<Player>,
    _mixer: Arc<dyn Mixer>,
    pub uri: String,
    pub title: String,
    since: Arc<std::sync::Mutex<Option<(u32, Instant)>>>, // where it was at when it last started playing
}

impl Sample {
    /// How far into the song it is.
    pub fn at_ms(&self) -> u64 {
        self.since.lock().unwrap().map_or(0, |(ms, at)| ms as u64 + at.elapsed().as_millis() as u64)
    }
}

pub fn sample(cx: &Cx) -> Option<Sample> {
    let (session, tok) = (cx.session.clone()?, cx.token.as_ref()?);
    let found = cx.rt.block_on(get(cx.http.get(format!("{API}/search")).bearer_auth(tok).query(&[("q", SAMPLE), ("type", "track"), ("limit", "1")])));
    let t = match found {
        Ok(v) => v["tracks"]["items"][0].clone(),
        Err(e) => {
            log::warn!("onboarding sample search: {e}");
            return None;
        }
    };
    let uri = t["uri"].as_str()?.to_string();
    let title = format!("{} · {}", t["name"].as_str().unwrap_or("?"), t["artists"][0]["name"].as_str().unwrap_or("?"));
    let _rt = cx.rt.enter();
    let mixer = mixer::find(None)?(MixerConfig::default()).ok()?;
    mixer.set_volume(cx.cache.volume().unwrap_or(u16::MAX));
    let backend = audio_backend::find(None)?;
    let player = Player::new(PlayerConfig::default(), session, mixer.get_soft_volume(), move || backend(None, AudioFormat::default()));
    let since = Arc::new(std::sync::Mutex::new(None));
    let (mut events, at) = (player.get_player_event_channel(), since.clone());
    cx.rt.spawn(async move {
        while let Some(ev) = events.recv().await {
            if let PlayerEvent::Playing { position_ms, .. } = ev {
                *at.lock().unwrap() = Some((position_ms, Instant::now()));
            }
        }
    });
    player.load(SpotifyUri::from_uri(&uri).ok()?, true, 0);
    Some(Sample { player, _mixer: mixer, uri, title, since })
}

/// A Web API GET's JSON; an error starts with the HTTP status, if there was one.
async fn get(r: reqwest::RequestBuilder) -> Result<Value, String> {
    let r = r.send().await.map_err(|e| e.to_string())?;
    let status = r.status();
    let body = r.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("{} {body:.200}", status.as_u16()));
    }
    serde_json::from_str(&body).map_err(|e| e.to_string())
}
