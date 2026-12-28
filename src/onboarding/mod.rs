// Onboarding: what `spot` runs in a terminal until spot is set up, and `spot setup` any time
// after. Four steps: the user's Spotify app, logging in (and approving the audio), Last.fm if
// they scrobble, and a few settings. Each step saves as it finishes and a finished one is
// skipped, so stopping part way picks up there next time. Once the audio is approved, Frieren's
// theme plays through the rest, and the player carries on with it when setup hands over.

mod choices;
mod lastfm;
mod spotify;
mod term;

use std::future::Future;

use crate::*;
use term::*;

const STEPS: usize = 4;

/// What setup says when it's stopped part way.
const STOPPED: &str = "setup stopped: run spot to pick up here";

/// A setting's new value, written to config.toml only if it differs from `now`, so settings left
/// alone keep following spot's defaults.
fn set_if_changed<T: PartialEq + ToString>(key: &str, new: T, now: T) -> Step<()> {
    if new != now {
        settings::set(key, &new.to_string())?;
    }
    Ok(())
}

/// Logged in, with audio approved: all the player needs to start without asking.
pub fn set_up() -> bool {
    client_id(settings::load().0.client_id).is_ok() && refresh_path().exists() && cache_dir().join("credentials.json").exists()
}

pub struct Cx {
    rt: tokio::runtime::Runtime,
    http: reqwest::Client,
    cache: Cache,
    redirect: String,
    again: bool,     // `spot setup`: offer to redo finished steps instead of skipping them
    redo_app: bool,  // the login failed: back to step 1 for another client id
    token: Option<String>,
    session: Option<Session>,
    who: Option<String>,
}

impl Cx {
    fn new(again: bool) -> Step<Cx> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
        let dir = cache_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let cache = Cache::new(Some(dir.clone()), Some(dir), None, None).map_err(|e| e.to_string())?;
        let redirect = std::env::var("SPOT_REDIRECT").unwrap_or_else(|_| REDIRECT.into());
        Ok(Cx { rt, http: reqwest::Client::new(), cache, redirect, again, redo_app: false, token: None, session: None, who: None })
    }

    /// Run `f` (a browser login) with a spinner until it's done, or None if they stopped waiting.
    fn wait<T: Send + 'static>(&self, what: &str, f: impl Future<Output = T> + Send + 'static) -> Option<T> {
        let h = self.rt.spawn(f);
        let mut w = Waiter::new(what);
        while !h.is_finished() {
            if w.tick() {
                drop(w);
                h.abort();
                // the login's listener is on its own thread: poke it so it lets go of the port
                poke(&self.redirect);
                poke(SESSION_REDIRECT);
                return None;
            }
        }
        drop(w);
        self.rt.block_on(h).ok()
    }
}

/// What's still playing when setup ends, for the player to carry on with.
pub struct Handoff {
    sample: spotify::Sample,
    _cx: Cx, // its runtime runs the sample
}

/// `spot` before it's set up. Err is the exit code.
pub fn first_run() -> Result<Option<Handoff>, i32> {
    let mut cx = Cx::new(false).map_err(fail)?;
    let screen = Screen::enter();
    let r = run(&mut cx).and_then(|s| enter("open spot").map(|_| s));
    drop(screen);
    match r {
        Ok(sample) => Ok(sample.map(|sample| Handoff { sample, _cx: cx })),
        Err(e) => Err(fail(e)),
    }
}

/// `spot setup`: every step again, each offering to keep what's there.
pub fn again() -> i32 {
    if !terminal::tty() {
        eprintln!("spot: setup needs a terminal");
        return 2;
    }
    let mut cx = match Cx::new(true) {
        Ok(cx) => cx,
        Err(e) => return fail(e),
    };
    let screen = Screen::enter();
    let r = run(&mut cx).and_then(|s| {
        let running = running();
        let restart = running && yes("Restart spot to apply?", true)?;
        if !running {
            enter("finish")?;
        }
        Ok((s, restart))
    });
    drop(screen);
    match r {
        Ok((sample, true)) => {
            if let Some(s) = &sample {
                s.player.stop();
            }
            if cli::client(vec!["quit".into()], false) == 0 { cli::launch(true) } else { 1 }
        }
        Ok(_) => 0,
        Err(e) => fail(e),
    }
}

fn fail(e: String) -> i32 {
    if e == "setup stopped" {
        println!("{STOPPED}");
        return 130;
    }
    eprintln!("spot: {e}");
    1
}

/// The steps, then a summary. The sample, if one's playing.
fn run(cx: &mut Cx) -> Step<Option<spotify::Sample>> {
    probe_terminal(); // light or dark, before anything reads stdin
    settings::write_template();
    loop {
        let (id, new_app) = spotify::app(cx)?;
        match spotify::login(cx, &id, new_app) {
            Err(e) if e == "change app" => cx.redo_app = true,
            r => break r?,
        }
    }
    let sample = spotify::sample(cx);
    if let Some(s) = &sample {
        now_playing(&s.title);
    }
    let scrobbling = lastfm::step(cx)?;
    let choices = choices::step()?;

    heading(STEPS, STEPS, "Ready");
    let p = pad();
    let row = |k: &str, v: &str| println!("{p}{} {} {v}", good("✓"), dim(&format!("{k:<8}")));
    row("Spotify", &cx.who.clone().unwrap_or_else(|| "logged in".into()));
    row("Last.fm", if scrobbling { "on" } else { "off" });
    row("Settings", &choices);
    gap();
    say(&format!("{} keys  {} search  {} hide  {} quit", accent("?"), accent("/"), accent("d"), accent("q")));
    gap();
    Ok(sample)
}

/// The player has started: it takes over the sample where it's got to, then the sample stops.
pub fn handoff(h: Handoff) {
    let s = &h.sample;
    let ok = cli::quiet(&["play", &s.uri]).is_some() && cli::quiet(&["set", &format!("seek={}", (s.at_ms() + 1500) / 1000)]).is_some();
    if ok {
        cli::wait_for(8, || cli::quiet(&["status"]).is_some_and(|st| st.starts_with("playing")));
    }
    s.player.stop();
}
