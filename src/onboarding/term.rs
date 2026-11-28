// What onboarding draws and reads: a screen per step on the alternate screen, lines in a column
// in the middle. Prompts read a line from stdin; waiting on the browser goes raw for a moment,
// for a spinner and esc to cancel.

use std::io::Write;

use ratatui::crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};

use crate::theme::{LIGHT, mix};

pub type Step<T> = Result<T, String>;

fn color() -> bool {
    std::env::var_os("NO_COLOR").is_none()
}

fn truecolor() -> bool {
    std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit")
}

fn paint(sgr: &str, s: &str) -> String {
    if color() { format!("\x1b[{sgr}m{s}\x1b[0m") } else { s.to_string() }
}

fn rgb(c: u32, fallback: &str, s: &str) -> String {
    if truecolor() { paint(&format!("38;2;{};{};{}", c >> 16, (c >> 8) & 0xff, c & 0xff), s) } else { paint(fallback, s) }
}

fn light() -> bool {
    LIGHT.load(std::sync::atomic::Ordering::Relaxed)
}

/// desert's accent, the theme spot opens in
pub fn accent(s: &str) -> String {
    rgb(if light() { 0xa8621c } else { 0xd0924a }, "33", s)
}
pub fn bold(s: &str) -> String {
    paint("1", s)
}
pub fn dim(s: &str) -> String {
    paint("2", s)
}
pub fn good(s: &str) -> String {
    rgb(if light() { 0x5b8a2a } else { 0x9cbf6b }, "32", s)
}
pub fn bad(s: &str) -> String {
    rgb(if light() { 0xb0472f } else { 0xc26a50 }, "31", s)
}

/// Blocks of a palette's colors, for picking a theme.
pub fn swatch(colors: &[u32]) -> String {
    if !color() || !truecolor() {
        return String::new();
    }
    colors.iter().map(|c| rgb(*c, "", "██")).collect()
}

/// `mix` for a dimmer color in the same hue
pub fn faded(c: u32) -> u32 {
    mix(c, if light() { 0xffffff } else { 0x000000 }, 0.35)
}

/// The left margin: the content is a column in the middle of the terminal.
pub fn pad() -> String {
    let w = terminal::size().map_or(80, |s| s.0 as usize);
    " ".repeat((w.saturating_sub(72) / 2).max(2))
}

pub fn say(s: &str) {
    let p = pad();
    for l in s.lines() {
        println!("{p}{l}");
    }
}

pub fn gap() {
    println!();
}

static FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NOW: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);

/// The alternate screen, for as long as setup runs; ctrl+c leaves it too.
pub struct Screen;

impl Screen {
    pub fn enter() -> Screen {
        extern "C" fn interrupted(_: libc::c_int) {
            let s = b"\x1b[?25h\x1b[?1049l  setup stopped: run spot to pick up here\n";
            unsafe {
                libc::write(2, s.as_ptr().cast(), s.len());
                libc::_exit(130);
            }
        }
        unsafe { libc::signal(libc::SIGINT, interrupted as *const () as libc::sighandler_t) };
        print!("\x1b[?1049h\x1b[H\x1b[2J");
        let _ = std::io::stdout().flush();
        FULL.store(true, std::sync::atomic::Ordering::Relaxed);
        Screen
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        leave();
    }
}

pub fn leave() {
    if FULL.swap(false, std::sync::atomic::Ordering::Relaxed) {
        print!("\x1b[?25h\x1b[?1049l");
        let _ = std::io::stdout().flush();
        unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
    }
}

/// What's playing, shown under the header from now on.
pub fn now_playing(s: &str) {
    *NOW.lock().unwrap() = Some(s.into());
}

/// A line for the top of the next screen (this one's about to be cleared).
pub fn carry(s: String) {
    NOTES.lock().unwrap().push(s);
}

/// A fresh screen: spot, the steps so far, what's playing, and the step's title.
pub fn heading(n: usize, total: usize, title: &str) {
    let p = pad();
    print!("\x1b[H\x1b[2J");
    let bar: Vec<String> = (1..=total).map(|i| if i <= n { accent("━━━━") } else { dim("────") }).collect();
    println!("\n{p}{} {}   {}", accent("●"), bold("spot"), bar.join(" "));
    match &*NOW.lock().unwrap() {
        Some(now) => println!("{p}{}", dim(&format!("♪ {now}"))),
        None => println!(),
    }
    println!("\n{p}{}\n", bold(title));
    let notes: Vec<String> = NOTES.lock().unwrap().drain(..).collect();
    for n in &notes {
        println!("{p}{n}");
    }
    if !notes.is_empty() {
        println!();
    }
}

pub fn ok(s: &str) {
    println!("{}{} {s}", pad(), good("✓"));
}

pub fn warn(s: &str) {
    println!("{}{} {s}", pad(), bad("!"));
}

/// A line from stdin; end of input (ctrl+d) stops setup.
fn line() -> Step<String> {
    let mut l = String::new();
    match std::io::stdin().read_line(&mut l) {
        Ok(0) | Err(_) => {
            println!();
            Err("setup stopped".into())
        }
        Ok(_) => Ok(l.trim().to_string()),
    }
}

/// A free answer; enter takes `default` if there is one.
pub fn ask(label: &str, default: Option<&str>) -> Step<String> {
    let d = default.map(|d| dim(&format!(" ({d})"))).unwrap_or_default();
    print!("{}{}{d} {} ", pad(), label, accent("›"));
    let _ = std::io::stdout().flush();
    let a = line()?;
    Ok(if a.is_empty() { default.unwrap_or_default().to_string() } else { a })
}

/// A prompt that stays one line while the answer's wrong: it's asked again in place, with why
/// in red under it. `err` starts it off showing one.
pub fn ask_until<T>(label: &str, default: Option<&str>, mut err: Option<String>, check: impl Fn(&str) -> Result<T, String>) -> Step<T> {
    loop {
        if let Some(e) = &err {
            // the reason on the line below, then back up to ask
            print!("\r\x1b[J\n{}{}\x1b[1A\r", pad(), bad(e));
        }
        let a = ask(label, default)?;
        // enter left the cursor on the reason's line: clear it, or go back up to ask again
        match check(&a) {
            Ok(v) => {
                print!("\r\x1b[J");
                let _ = std::io::stdout().flush();
                return Ok(v);
            }
            Err(e) => {
                print!("\x1b[1A");
                err = Some(e);
            }
        }
    }
}

pub fn yes(label: &str, default: bool) -> Step<bool> {
    loop {
        let hint = if default { "Y/n" } else { "y/N" };
        print!("{}{label} {} {} ", pad(), dim(&format!("[{hint}]")), accent("›"));
        let _ = std::io::stdout().flush();
        match line()?.to_lowercase().as_str() {
            "" => return Ok(default),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {}
        }
    }
}

/// One of `options` by its number; enter takes `default`.
pub fn pick(label: &str, options: &[String], default: usize) -> Step<usize> {
    let p = pad();
    println!("{p}{label}");
    for (i, o) in options.iter().enumerate() {
        println!("{p} {}  {o}", if i == default { accent(&(i + 1).to_string()) } else { dim(&(i + 1).to_string()) });
    }
    loop {
        let a = ask("", Some(&(default + 1).to_string()))?;
        match a.parse::<usize>() {
            Ok(n) if (1..=options.len()).contains(&n) => return Ok(n - 1),
            _ => warn(&format!("a number from 1 to {}", options.len())),
        }
    }
}

/// "↵ to": waits for enter, and only enter (keys read raw, so nothing typed shows).
pub fn enter(to: &str) -> Step<()> {
    print!("{}{}\x1b[?25l", pad(), dim(&format!("↵ {to}")));
    let _ = std::io::stdout().flush();
    let _ = terminal::enable_raw_mode();
    let r = loop {
        match event::read() {
            Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Enter => break Ok(()),
                KeyCode::Char('c' | 'd') if k.modifiers.contains(KeyModifiers::CONTROL) => break Err("setup stopped".to_string()),
                _ => {}
            },
            Err(e) => break Err(e.to_string()),
            _ => {}
        }
    };
    let _ = terminal::disable_raw_mode();
    print!("\x1b[?25h\r\n");
    let _ = std::io::stdout().flush();
    r
}

/// For the browser: a spinner, and esc or enter to stop waiting. Raw mode while it lives. The
/// spinner goes to stderr; stdout is caught meanwhile, so what librespot prints ("Browse to: …")
/// can't land in the middle of it: a link it prints shows above the spinner instead.
/// Over ssh the browser's on another computer, where the page a login lands on
/// (http://127.0.0.1:…?code=…) doesn't load: its address, pasted here, is sent on to the login
/// listening here, which carries on as if the browser had got through.
pub struct Waiter {
    what: String,
    frame: usize,
    typed: String,
    out: Option<(i32, std::fs::File)>, // the real stdout, and the pipe it's diverted into
    caught: String,
}

impl Waiter {
    pub fn new(what: &str) -> Waiter {
        let _ = std::io::stdout().flush();
        let _ = terminal::enable_raw_mode();
        let _ = execute!(std::io::stderr(), EnableBracketedPaste);
        eprint!("\x1b[?25l");
        Waiter { what: what.into(), frame: 0, typed: String::new(), out: divert(), caught: String::new() }
    }

    /// Draws a frame and waits ~100ms for a key: true to stop waiting.
    pub fn tick(&mut self) -> bool {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        self.show_caught();
        self.frame += 1;
        let spin = accent(FRAMES[self.frame % FRAMES.len()]);
        let p = pad();
        if self.typed.is_empty() {
            eprint!("\r\x1b[2K{p}{spin} {}  {}", self.what, dim("esc cancels"));
        } else {
            let tail: String = self.typed.chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
            eprint!("\r\x1b[2K{p}{spin} {} {tail}  {}", accent("›"), dim("↵ send"));
        }
        if !event::poll(std::time::Duration::from_millis(100)).unwrap_or(false) {
            return false;
        }
        match event::read() {
            Ok(Event::Paste(p)) => self.typed.push_str(p.trim()),
            Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.clear();
                    leave();
                    println!("  setup stopped: run spot to pick up here");
                    std::process::exit(130);
                }
                KeyCode::Char(c) => self.typed.push(c),
                KeyCode::Backspace => _ = self.typed.pop(),
                KeyCode::Esc if !self.typed.is_empty() => self.typed.clear(),
                KeyCode::Enter if !self.typed.is_empty() => {
                    let url = std::mem::take(&mut self.typed);
                    if let Err(e) = forward(url.trim()) {
                        eprint!("\r\x1b[2K{}{} {e}\r\n", pad(), bad("!"));
                    }
                }
                KeyCode::Esc => return true,
                _ => {}
            },
            _ => {}
        }
        false
    }

    /// Whole lines printed meanwhile, above the spinner: a login link as one to click.
    fn show_caught(&mut self) {
        use std::io::Read;
        let _ = std::io::stdout().flush();
        let Some((_, pipe)) = &mut self.out else { return };
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = pipe.read(&mut buf) {
            self.caught.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        while let Some(i) = self.caught.find('\n') {
            let line: String = self.caught.drain(..=i).collect();
            let line = line.trim();
            let shown = match line.strip_prefix("Browse to: ") {
                // a long link: from the left edge, so it wraps as one block
                Some(url) if crate::remote() => format!(
                    "{}\r\n\r\n{}\r\n\r\n{}{}",
                    dim("Open this in a browser:"), accent(url), pad(),
                    dim("then paste the address it ends on here (that page won't load)"),
                ),
                Some(url) => format!("{}\r\n\r\n{}", dim("Didn't open? This is the page:"), dim(url)),
                None if line.is_empty() => continue,
                None => dim(line),
            };
            eprint!("\r\x1b[2K{}{shown}\r\n\r\n", pad());
        }
    }

    fn clear(&mut self) {
        self.show_caught();
        if let Some((fd, _)) = self.out.take() {
            let _ = std::io::stdout().flush();
            unsafe {
                libc::dup2(fd, 1);
                libc::close(fd);
            }
        }
        eprint!("\r\x1b[2K\x1b[?25h");
        let _ = execute!(std::io::stderr(), DisableBracketedPaste);
        let _ = terminal::disable_raw_mode();
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A login's landing page, pasted: asked of the login listening here, as the browser would have.
fn forward(pasted: &str) -> Result<(), String> {
    use std::io::Read;
    let url = reqwest::Url::parse(pasted).map_err(|_| "That's not an address: copy the whole thing, from http://".to_string())?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    let answer = url.query_pairs().any(|(k, _)| matches!(k.as_ref(), "code" | "token" | "error"));
    if !local || !answer {
        return Err("That's not the page the login ends on: it starts http://127.0.0.1 and has code= in it".into());
    }
    let addr = url.socket_addrs(|| None).ok().and_then(|a| a.first().copied()).ok_or("bad address")?;
    let mut c = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2))
        .map_err(|_| "Nothing is waiting for that page: is it from this login?".to_string())?;
    let _ = c.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let path = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    write!(c, "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let _ = c.read(&mut [0u8; 1024]);
    Ok(())
}

/// Point stdout at a pipe: the real stdout's fd, and the pipe's (non-blocking) reading end.
fn divert() -> Option<(i32, std::fs::File)> {
    use std::os::fd::FromRawFd;
    let mut fds = [0; 2];
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return None;
        }
        libc::fcntl(fds[0], libc::F_SETFL, libc::O_NONBLOCK);
        let saved = libc::dup(1);
        if saved < 0 || libc::dup2(fds[1], 1) < 0 {
            libc::close(fds[0]);
            libc::close(fds[1]);
            return None;
        }
        libc::close(fds[1]);
        Some((saved, std::fs::File::from_raw_fd(fds[0])))
    }
}

/// Onto the clipboard, for pasting into a web form. True if it worked.
pub fn copy(s: &str) -> bool {
    use std::process::{Command, Stdio};
    if crate::remote() {
        return false; // it'd be the other computer's clipboard
    }
    let Ok(mut c) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() else { return false };
    let wrote = c.stdin.take().is_some_and(|mut i| i.write_all(s.as_bytes()).is_ok());
    wrote && c.wait().is_ok_and(|s| s.success())
}

pub fn hex32(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
}
