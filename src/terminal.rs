// A terminal is a disposable client of the background player. Only terminal output crosses
// this connection; closing it never stops audio or discards the player's state.
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Mutex, atomic::{AtomicU64, Ordering::Relaxed}},
};

use ratatui::{Terminal, TerminalOptions, Viewport, backend::CrosstermBackend, layout::Rect};
use ratatui_image::picker::Picker;
use crate::*;

/// Buffered: a frame is thousands of small writes, and each would be a system call.
type Out = io::BufWriter<UnixStream>;
type Screen = Terminal<CrosstermBackend<Out>>;

/// The player's last words before it closes a terminal: an OSC (which terminals ignore) carrying
/// what the client prints once the terminal is restored.
const FAREWELL: &[u8] = b"\x1b]spot;";

pub struct Attachment {
    id: u64,
    out: UnixStream,
    area: Rect,
    light: bool,
    bg: u32,
    picker: Picker,
    caps: String,
}

pub struct Display {
    id: u64,
    screen: Screen,
    conn: UnixStream,
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = self.conn.shutdown(Shutdown::Both);
    }
}

pub enum Event {
    Input(Vec<u8>),
    Resize(Rect),
    Closed,
}

fn area(w: u16, h: u16) -> Rect {
    Rect::new(0, 0, w.clamp(1, 1000), h.clamp(1, 1000))
}

/// A cleared screen of `area`. Clears and resizes go through here rather than ratatui's, which ask
/// the real terminal where the cursor is, and the background player has no terminal to ask.
fn screen(mut out: UnixStream, area: Rect) -> io::Result<Screen> {
    out.write_all(b"\x1b[H\x1b[2J")?;
    Terminal::with_options(CrosstermBackend::new(io::BufWriter::with_capacity(64 * 1024, out)), TerminalOptions { viewport: Viewport::Fixed(area) })
}

/// Called by the socket thread after the text handshake. Upstream frames are K + length +
/// raw input, or R + width + height (all integers big endian). Downstream is terminal output.
pub fn serve(mut conn: UnixStream, args: &[String], tx: mpsc::Sender<Msg>) {
    let parsed = || -> Option<_> {
        // older clients send no caps
        if !matches!(args.len(), 8 | 9) || args[1] != "1" { return None; }
        Some((area(args[2].parse().ok()?, args[3].parse().ok()?), args[4] == "1", args[5].parse().ok()?))
    };
    let Some((area, light, bg)) = parsed() else {
        let _ = writeln!(conn, "2\nunsupported attach protocol; update spot and restart the player");
        return;
    };
    let picker = art::picker(&args[6], &args[7]);
    let Ok(out) = conn.try_clone() else { return };
    // A terminal that stops reading must never hold up playback indefinitely.
    let _ = out.set_write_timeout(Some(Duration::from_millis(200)));
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Relaxed);
    if tx.send(Msg::Attach(Attachment { id, out, area, light, bg, picker, caps: args.get(8).cloned().unwrap_or_default() })).is_err() { return; }
    while let Ok(event) = read_event(&mut conn) {
        if tx.send(Msg::Terminal { id, event }).is_err() { return; }
    }
    let _ = tx.send(Msg::Terminal { id, event: Event::Closed });
}

fn read_event(input: &mut impl Read) -> io::Result<Event> {
    let mut kind = [0];
    input.read_exact(&mut kind)?;
    match kind[0] {
        b'K' => {
            let mut len = [0; 2];
            input.read_exact(&mut len)?;
            let len = u16::from_be_bytes(len) as usize;
            if len > 1024 { return Err(io::Error::other("input frame too large")); }
            let mut bytes = vec![0; len];
            input.read_exact(&mut bytes)?;
            Ok(Event::Input(bytes))
        }
        b'R' => {
            let mut size = [0; 4];
            input.read_exact(&mut size)?;
            Ok(Event::Resize(area(u16::from_be_bytes([size[0], size[1]]), u16::from_be_bytes([size[2], size[3]]))))
        }
        _ => Err(io::Error::other("invalid terminal frame")),
    }
}

impl App {
    pub fn attach_terminal(&mut self, mut a: Attachment) {
        // the newest terminal wins: dropping the old one disconnects it, and its client restores that terminal
        self.detach_terminal_saying("detached: spot opened in another terminal");
        if a.out.write_all(b"0\n").is_err() { return; }
        let Ok(conn) = a.out.try_clone() else { return };
        match screen(a.out, a.area) {
            Ok(screen) => {
                LIGHT.store(a.light, Relaxed);
                BG.store(a.bg, Relaxed);
                let has = |cap: &str| a.caps.split(',').any(|c| c == cap);
                TRUECOLOR.store(has("truecolor"), Relaxed);
                self.art = art::Art::new(a.picker);
                self.light = Default::default();
                self.light.ear = Some(tap::Ear::default());
                self.light.blocks = if has("octants") { canvas::Blocks::Octants } else { canvas::Blocks::Halves };
                self.light.glow.able = self.art.kitty() && has("truecolor") && a.bg != NO_BG;
                self.terminal = Some(Display { id: a.id, screen, conn });
            }
            Err(e) => {
                let _ = conn.shutdown(Shutdown::Both);
                log::warn!("attach: {e}");
            }
        }
    }

    pub fn detach_terminal(&mut self) {
        self.terminal = None;
        self.art = Default::default();
        if let Some(s) = &mut self.light.shape {
            s.save();
        }
        self.light = Default::default();
        self.hits.clear();
    }

    /// Detach, leaving `note` printed in that terminal.
    pub fn detach_terminal_saying(&mut self, note: &str) {
        if let Some(t) = &mut self.terminal {
            let out = t.screen.backend_mut();
            let _ = out.write_all(FAREWELL).and_then(|_| write!(out, "{note}\x07")).and_then(|_| out.flush());
        }
        self.detach_terminal();
    }

    pub fn terminal_event(&mut self, id: u64, event: Event) {
        if self.terminal.as_ref().is_none_or(|t| t.id != id) { return; }
        match event {
            Event::Closed => self.detach_terminal(),
            Event::Input(bytes) => {
                for msg in keys::parse_input(&bytes) {
                    self.on_msg(msg);
                    if self.terminal.is_none() || self.quit { break; }
                }
            }
            Event::Resize(area) => {
                let Some(t) = &mut self.terminal else { return };
                match t.conn.try_clone().and_then(|out| screen(out, area)) {
                    Ok(screen) => {
                        t.screen = screen;
                        self.art.again();
                        self.light.glow.again();
                    }
                    Err(_) => self.detach_terminal(),
                }
            }
        }
    }

    pub fn query_background(&mut self) {
        if let Some(t) = &mut self.terminal {
            let _ = t.screen.backend_mut().write_all(b"\x1b]11;?\x1b\\");
            let _ = t.screen.backend_mut().flush();
        }
    }

    pub fn draw_terminal(&mut self) {
        let Some(mut t) = self.terminal.take() else { return };
        self.light_up();
        self.hits.clear();
        let start = Instant::now();
        // shown whole (synchronized output), where the terminal can: no tearing part way through
        let drawn = t.screen.backend_mut().write_all(b"\x1b[?2026h").and_then(|_| {
            let screen = t.screen.draw(|f| draw(f, self))?.area;
            let p = lights(&self.light, &theme(&self.light));
            let (turning, out) = (self.light.turning(), t.screen.backend_mut());
            self.light.glow.send(out, &p, screen, turning)?;
            out.write_all(b"\x1b[?2026l").and_then(|_| io::Write::flush(out))
        });
        // smoothed, so one slow frame doesn't show
        self.light.cost = (self.light.cost * 7 + start.elapsed()) / 8;
        match drawn {
            Ok(_) => {
                self.terminal = Some(t);
                self.sync_art();
            }
            Err(e) => {
                log::debug!("terminal detached: {e}");
                self.detach_terminal();
            }
        }
    }
}

/// Whether stdin and stdout are a terminal, which the TUI and setup need.
pub(crate) fn tty() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Plain `spot` starts the player if necessary and then attaches. Until spot is set up, it's
/// onboarding first, in this terminal.
pub fn launch() -> i32 {
    if !tty() {
        eprintln!("spot: the TUI needs a terminal; `spot start` plays in the background");
        return 2;
    }
    if !running() {
        let handoff = if onboarding::set_up() { None } else {
            match onboarding::first_run() {
                Ok(h) => h,
                Err(code) => return code,
            }
        };
        let code = cli::launch(false);
        if code != 0 { return code; }
        if let Some(h) = handoff { onboarding::handoff(h); }
    }
    client()
}

/// Restore the terminal even if the server disconnects or a local write fails.
struct Restore {
    kitty: bool, // it was showing kitty graphics, which outlive the alternate screen in some terminals
}
impl Drop for Restore {
    fn drop(&mut self) {
        if self.kitty {
            let _ = io::stdout().write_all(b"\x1b_Ga=d,d=A,q=2\x1b\\");
        }
        let _ = io::stdout().write_all(b"\x1b[?1006l\x1b[?1002l\x1b[?1004l\x1b[?2031l\x1b[?2026l\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        let _ = ratatui::crossterm::terminal::disable_raw_mode();
    }
}

/// Attach this terminal (launch has checked it is one) to the running player.
fn client() -> i32 {
    let conn = match cli::connect() {
        Ok(conn) => conn,
        Err(code) => return code,
    };
    match attach(conn) {
        Ok(note) => {
            if let Some(note) = note { println!("spot: {note}"); }
            0
        }
        Err(e) => { eprintln!("spot: {e}"); 1 }
    }
}

/// What this terminal can show beyond the basics. The player can't look: it may have been started
/// from somewhere else entirely (the launcher, a script).
fn caps() -> String {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let mut caps = vec![];
    if ["truecolor", "24bit"].iter().any(|v| var("COLORTERM").contains(v)) {
        caps.push("truecolor");
    }
    // these draw octants themselves, whatever the font has; inside tmux the outer one still does
    let (program, term) = (var("TERM_PROGRAM"), var("TERM"));
    let draws = ["ghostty", "kitty", "wezterm"].iter().any(|t| program.to_lowercase().contains(t) || term.contains(t)) || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some() || std::env::var_os("KITTY_WINDOW_ID").is_some();
    if draws && std::env::var("SPOT_BLOCKS").as_deref() != Ok("half") {
        caps.push("octants");
    }
    caps.join(",")
}

fn attach(mut conn: UnixStream) -> io::Result<Option<String>> {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
    probe_terminal();
    let mut restore = Restore { kitty: false };
    io::stdout().write_all(b"\x1b[?1049h\x1b[?25l").and_then(|_| io::stdout().flush())?;
    let [protocol, cell] = art::query_terminal();
    restore.kitty = protocol == "kitty";
    let (w, h) = ratatui::crossterm::terminal::size()?;
    writeln!(conn, "attach\t1\t{w}\t{h}\t{}\t{}\t{protocol}\t{cell}\t{}", u8::from(LIGHT.load(Relaxed)), BG.load(Relaxed), caps())?;
    let mut output = BufReader::new(conn.try_clone()?);
    let mut reply = String::new();
    output.read_line(&mut reply)?;
    if reply.trim() != "0" {
        reply.clear();
        output.read_line(&mut reply)?;
        return Err(io::Error::other(if reply.is_empty() { "player doesn't support attach; restart it after upgrading" } else { reply.trim() }));
    }
    let _ = conn.set_read_timeout(None);
    ratatui::crossterm::terminal::enable_raw_mode()?;
    // the mouse (clicks, drags, the wheel), and whether this terminal has the keyboard
    io::stdout().write_all(b"\x1b[?1002h\x1b[?1006h\x1b[?1004h")?;
    if std::env::var_os("SPOT_THEME").is_none() {
        io::stdout().write_all(b"\x1b[?2031h\x1b[?996n")?;
    }
    io::stdout().flush()?;
    let input = Arc::new(Mutex::new(conn));
    let keys = input.clone();
    std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buf = [0u8; 1024];
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 { break; }
            let mut conn = keys.lock().unwrap_or_else(|e| e.into_inner());
            if conn.write_all(b"K").and_then(|_| conn.write_all(&(n as u16).to_be_bytes())).and_then(|_| conn.write_all(&buf[..n])).is_err() { break; }
        }
        let _ = keys.lock().unwrap_or_else(|e| e.into_inner()).shutdown(Shutdown::Both);
    });
    std::thread::spawn(move || {
        let mut last = (w, h);
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let Ok(now) = ratatui::crossterm::terminal::size() else { continue };
            if now == last { continue; }
            last = now;
            let mut conn = input.lock().unwrap_or_else(|e| e.into_inner());
            if conn.write_all(b"R").and_then(|_| conn.write_all(&now.0.to_be_bytes())).and_then(|_| conn.write_all(&now.1.to_be_bytes())).is_err() { break; }
        }
    });
    let mut buf = [0; 16 * 1024];
    let mut stdout = io::stdout().lock();
    let mut tail = Vec::new();  // the end of the output, where a farewell would be
    loop {
        let n = output.read(&mut buf)?;
        if n == 0 { break; }
        stdout.write_all(&buf[..n]).and_then(|_| stdout.flush())?;
        tail.extend_from_slice(&buf[..n]);
        tail.drain(..tail.len().saturating_sub(256));
    }
    Ok(farewell(&tail))
}

fn farewell(tail: &[u8]) -> Option<String> {
    let start = tail.windows(FAREWELL.len()).rposition(|w| w == FAREWELL)? + FAREWELL.len();
    let note = tail[start..].strip_suffix(b"\x07")?;
    Some(String::from_utf8_lossy(note).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farewell_is_the_last_note() {
        assert_eq!(farewell(b"\x1b[2Jscreen\x1b]spot;detached\x07").as_deref(), Some("detached"));
        assert_eq!(farewell(b"\x1b[2Jscreen"), None);
        assert_eq!(farewell(b"\x1b]spot;cut off"), None);
    }

    #[test]
    fn protocol_rejects_truncated_and_oversized_input() {
        for bytes in [b"K\x00\x02x".as_slice(), b"K\x04\x01", b"R\x00", b"?"] {
            assert!(read_event(&mut &bytes[..]).is_err());
        }
    }

    #[test]
    fn terminal_connection_renders_resizes_and_disconnects_independently() {
        // Attach twice to the same message loop: disconnecting a display does not end it.
        let (tx, rx) = mpsc::channel();
        for _ in 0..2 {
            let (mut client, server) = UnixStream::pair().unwrap();
            client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let tx = tx.clone();
            let thread = std::thread::spawn(move || {
                serve(server, &["attach", "1", "80", "24", "0", "0", "halfblocks", "10x20"].map(String::from), tx);
            });
            let Msg::Attach(a) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("expected attach") };
            let conn = a.out.try_clone().unwrap();
            let mut display = Display { id: a.id, screen: screen(a.out, a.area).unwrap(), conn };
            display.screen.draw(|f| f.render_widget(Paragraph::new("attached"), f.area())).unwrap();
            io::Write::flush(display.screen.backend_mut()).unwrap();
            let mut bytes = [0; 4096];
            let n = client.read(&mut bytes).unwrap();
            assert!(String::from_utf8_lossy(&bytes[..n]).contains("attached"));
            client.write_all(b"K\x00\x01dR\x00\x64\x00\x28").unwrap();
            let Msg::Terminal { id, event: Event::Input(input) } = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("expected input") };
            assert_eq!(id, display.id);
            assert_eq!(input, b"d");
            let Msg::Terminal { event: Event::Resize(area), .. } = rx.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("expected resize") };
            display.screen = screen(display.conn.try_clone().unwrap(), area).unwrap();
            assert_eq!(display.screen.get_frame().area(), Rect::new(0, 0, 100, 40));
            drop(display);
            assert!(matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Msg::Terminal { event: Event::Closed, .. }));
            thread.join().unwrap();
        }
    }
}
