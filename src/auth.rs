// Logging in: the user's Spotify app, the Web API token and the audio session.

use crate::*;

/// The user's Spotify app client id: env, then config.toml (onboarding saves it there).
pub fn client_id(saved: Option<String>) -> Result<String, String> {
    std::env::var("SPOT_CLIENT_ID").ok().or(saved).ok_or_else(|| NOT_SET_UP.into())
}

/// Over ssh (or with SPOT_NO_BROWSER set): the browser is on another computer, so links are
/// shown rather than opened, and the page a login lands on is pasted back (onboarding's Waiter).
pub fn remote() -> bool {
    ["SPOT_NO_BROWSER", "SSH_CONNECTION", "SSH_TTY"].iter().any(|v| std::env::var_os(v).is_some())
}

/// Onto the clipboard (a login's web form, `y`'s link). True if it worked.
pub fn copy(s: &str) -> bool {
    use std::{io::Write, process::{Command, Stdio}};
    if remote() {
        return false; // it'd be the other computer's clipboard
    }
    let Ok(mut c) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() else { return false };
    let wrote = c.stdin.take().is_some_and(|mut i| i.write_all(s.as_bytes()).is_ok());
    wrote && c.wait().is_ok_and(|s| s.success())
}

/// Open a page in the browser, unless it's on another computer: false if it didn't.
pub fn browse(url: &str) -> bool {
    !remote() && open::that(url).is_ok()
}

/// An OAuth client that opens its login page in the browser (unless that's on another computer).
pub fn oauth_client(id: &str, redirect: &str, scopes: Vec<&str>) -> Result<OAuthClient, String> {
    let b = OAuthClientBuilder::new(id, redirect, scopes);
    let b = if remote() { b } else { b.open_in_browser() };
    b.build().map_err(|e| e.to_string())
}

pub fn save_refresh(path: &PathBuf, tok: &str) {
    let _ = fs::write(path, tok);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
}

/// The same device id every run, so the other Spotify apps see one spot, not a new one each start.
pub fn session_config() -> SessionConfig {
    let path = cache_dir().join("device_id");
    let id = fs::read_to_string(&path).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 32).unwrap_or_else(|| {
        let id = format!("{:032x}", rand::random::<u128>());
        let _ = fs::write(&path, &id);
        id
    });
    SessionConfig { device_id: id, ..Default::default() }
}

pub async fn connect(cache: &Cache, creds: Option<Credentials>) -> Result<Session, String> {
    let s = Session::new(session_config(), Some(cache.clone()));
    login(&s, cache, creds).await?;
    Ok(s)
}

pub async fn login(s: &Session, cache: &Cache, creds: Option<Credentials>) -> Result<(), String> {
    let creds = creds.or_else(|| cache.credentials()).ok_or("no saved login")?;
    s.connect(creds, true).await.map_err(|e| format!("login failed: {e}"))
}

/// Streaming + internal APIs need a session from Spotify's own client id. Only needed once:
/// librespot stores reusable credentials afterwards. Never used for the Web API.
pub async fn approve_session(cache: &Cache) -> Result<Session, String> {
    let oauth = oauth_client(SESSION_CLIENT_ID, SESSION_REDIRECT, vec!["streaming"])?;
    let t = browser_login(Arc::new(oauth), SESSION_REDIRECT).await?;
    connect(cache, Some(Credentials::with_access_token(t.access_token))).await
}

/// Log the player's (not yet connected) session in with the saved credentials, in the background.
pub async fn start_session(s: Session, cache: Cache, tx: mpsc::Sender<Msg>) {
    let r = match login(&s, &cache, None).await {
        Ok(()) => Ok(s),
        Err(_) => {
            let _ = tx.send(Msg::Status("approve the audio session in your browser…".into()));
            approve_session(&cache).await
        }
    };
    let _ = tx.send(Msg::Connected(r));
}

/// Browser login, off the runtime: librespot's callback listener blocks its thread.
pub async fn browser_login(oauth: Arc<OAuthClient>, redirect: &str) -> Result<librespot_oauth::OAuthToken, String> {
    let (otx, orx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let r = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|rt| rt.block_on(oauth.get_access_token_async()).map_err(|e| format!("login: {e}")));
        let _ = otx.send(r);
    });
    match tokio::time::timeout(Duration::from_secs(300), orx).await {
        Ok(r) => r.map_err(|_| "login: aborted".to_string())?,
        Err(_) => {
            poke(redirect);
            Err("login timed out".into())
        }
    }
}

/// Nobody's coming back from the browser: poke the login's listener so it gives up the port.
pub fn poke(redirect: &str) {
    if let Some(addrs) = reqwest::Url::parse(redirect).ok().and_then(|u| u.socket_addrs(|| None).ok()) {
        for a in addrs {
            let _ = std::net::TcpStream::connect_timeout(&a, Duration::from_secs(1));
        }
    }
}
