// `spot <command>`: sends its arguments to the running player (ctl.rs) and prints the answer.
// `start` and `quit` are handled here, since they start and stop the player process itself.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
};

use crate::*;

pub const COMMANDS: &[&str] = &["start", "quit", "status", "library", "show", "history", "radio", "search", "play", "queue", "add", "remove", "set", "next", "prev", "watch"];

pub const USAGE: &str = "\
spot: a small Spotify player. `spot` alone opens the TUI, starting the player in the background
if needed (and taking the TUI from any other terminal); d closes it and the music keeps playing.
These commands control the running player, for scripts and agents. Things are named by uri:
status, search and library print them (open.spotify.com links work too). Pass -q / --quiet on
any command to suppress output on success (errors still print to stderr).

  spot start                 start it in the background, without a TUI; returns once it's ready.
                             Exit code 3 from any command means it isn't running
  spot --headless            the same in the foreground, for a launchd / systemd service
  spot quit                  stop it (the next start is paused where it was)
  spot setup                 set up again: the Spotify app, login, Last.fm, settings
  spot clean                 clear cached songs, lists and covers (keeps the login)
  spot -v, --version         which spot this is
  spot status [-n 5]         what's playing, the list it's from, shuffle, repeat, volume, the
                             queue, then the list's next 5 songs
  spot library               Liked Songs, your playlists, and the podcasts you follow
  spot show <uri|playlist> [-n 50] [--offset 0] [--filter <words>]
                             list the songs in an album, playlist (by uri or name), artist, show
                             or `liked` without playing it (-n 0 prints all)
  spot history [-n 20]       songs played recently, newest first
  spot radio [<uri>] [-n 50] [--play]
                             Spotify's radio for a song (the playing song if omitted); lists the
                             tracks, or starts playing them with --play
  spot search <words> [--type track|album|artist|playlist|show|episode] [-n 10]
                             songs by default (song and podcast work as types too); Spotify's
                             filters work: 'artist:radiohead year:1997'
  spot search -1|--one [--type ...] <query>...
                             resolve several queries at once, printing only the top hit for each
  spot play <uri> [--from <song uri>]
                             a song or episode plays now, then the queue and the list carry on;
                             an album, artist (all its songs), playlist or show becomes the list
                             (--from starts it at that song)
  spot queue <uri>...        set the whole queue, in order (what's queued now and isn't listed is
                             dropped); it plays before the list carries on. An album or playlist
                             adds all its songs. A first song that has started playing since you
                             read the queue is left out. `spot queue clear` empties it
  spot queue add <uri>...    append songs (or an album/playlist) to the end of the queue
  spot queue next <uri>...   insert songs at the front of the queue, to play next
  spot add <where>... [<uri>...]
                             save songs to Liked Songs and your playlists: where is `liked`, or a
                             playlist's name (or enough of it) or uri; the songs are track, episode,
                             album or artist uris, else the one playing. A playlist that has a
                             song already doesn't get it twice. `spot add liked 'bops!'`
  spot remove <where>... [<uri>...]
                             the same, taking them out (every copy, from a playlist)
  spot set paused=yes volume=40 shuffle=on repeat=all crossfade=5 seek=1:30
                             any of them, at once; volume and seek take +10 / -10 too,
                             repeat is off, all or one, crossfade is 0-12 (seconds) or off
  spot next | prev           skip ahead or back (after a song's first 3s, prev restarts it)
  spot watch [--before 30]   a line per event as it happens: track (a new song), playing, paused,
                             modes, skip (a media key skipped or seeked), end (nothing left to
                             play; with autoplay on, the last song's radio follows), ending (30s
                             before a song ends, with what's next)

Whatever changes playback prints the status after (unless -q); add and remove say what they did.";

/// True once no player holds the lock: after a quit, the old one may still be finishing up
/// (sending a scrobble) for a moment after its socket is gone.
fn lock_free() -> bool {
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(cache_dir().join("lock"));
    f.is_ok_and(|f| f.try_lock().is_ok())
}

/// Wait up to `secs` for `ok`.
pub(crate) fn wait_for(secs: u64, ok: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Send the arguments, print the reply: an exit code line, then text (an error's on stderr).
/// `watch` keeps printing event lines as they come. `quiet` suppresses stdout on success.
pub fn client(mut args: Vec<String>, mut quiet: bool) -> i32 {
    if args.first().is_some_and(|c| c != "search") {
        let mut i = 1;
        while i < args.len() {
            if matches!(args[i].as_str(), "-q" | "--quiet") {
                args.remove(i);
                quiet = true;
            } else {
                i += 1;
            }
        }
    }
    match args[0].as_str() {
        "start" => return launch(!quiet),
        "quit" => return quit(!quiet),
        _ => {}
    }
    let conn = match connect() {
        Ok(c) => c,
        Err(code) => return code,
    };
    let watching = args[0] == "watch";
    if !watching {
        let _ = conn.set_read_timeout(Some(Duration::from_secs(100)));
    }
    if (&conn).write_all(format!("{}\n", args.join("\t")).as_bytes()).is_err() {
        eprintln!("spot: couldn't send the request");
        return 1;
    }
    let mut lines = BufReader::new(&conn).lines().map_while(Result::ok);
    let Some(code) = lines.next().and_then(|l| l.parse::<i32>().ok().or(l.starts_with('{').then_some(-1))) else {
        eprintln!("spot: no reply (did it quit?)");
        return 1;
    };
    if code < 0 {
        eprintln!("spot: the running spot is an older version: `spot quit`, then start it again");
        return 1;
    }
    let mut printed = false;
    for line in lines {
        match (code, printed) {
            (0, _) if quiet => {}
            (0, _) | (_, true) => println!("{line}"),
            _ => eprintln!("spot: {line}"),
        }
        printed = true;
    }
    // the player hung up on a watcher: it quit
    if watching && code == 0 {
        if !quiet {
            println!("spot quit");
        }
        return 3;
    }
    code
}

/// `spot start`, or `spot` before it attaches: run `spot --headless` detached from this terminal
/// (its own process group, no stdio, so whatever started it can exit or close), and wait until it
/// answers. `say` prints how that went; the TUI doesn't, or the line would be waiting in the
/// terminal when it closes.
pub fn launch(say: bool) -> i32 {
    if running() {
        if say {
            println!("spot is already running");
        }
        return 0;
    }
    if !onboarding::set_up() {
        eprintln!("spot: {NOT_SET_UP}");
        return 1;
    }
    if !wait_for(5, lock_free) {
        eprintln!("spot: another spot is still running (or shutting down); try again in a moment");
        return 1;
    }
    use std::{os::unix::process::CommandExt, process::Stdio};
    let exe = std::env::current_exe().unwrap_or_else(|_| "spot".into());
    let mut child = match std::process::Command::new(exe)
        .arg("--headless")
        .env_remove("NO_COLOR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("spot: couldn't start: {e}");
            return 1;
        }
    };
    let log = cache_dir().join("log");
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(Some(st)) = child.try_wait() {
            // another spot took the lock first, or startup failed
            let why = fs::read_to_string(&log).ok().and_then(|l| l.lines().rev().find(|l| l.contains("exiting:")).map(String::from));
            eprintln!("spot: the player exited ({st}): {}", why.as_deref().unwrap_or("see the log"));
            eprintln!("log: {}", log.display());
            return 1;
        }
        if running() {
            if say {
                println!("spot is running in the background (pid {}); `spot quit` stops it", child.id());
            }
            return 0;
        }
    }
    eprintln!("spot: started (pid {}) but isn't answering yet; see {}", child.id(), log.display());
    1
}

/// `spot quit`: ask the player to stop, then wait until it has, so a `spot start` right after
/// doesn't find the old one.
fn quit(say: bool) -> i32 {
    let conn = match connect() {
        Ok(c) => c,
        Err(code) => return code,
    };
    let _ = (&conn).write_all(b"quit\n");
    let mut reply = String::new();
    let _ = BufReader::new(&conn).read_line(&mut reply);
    // a player from before the text protocol talks JSON; ask it that way, so `quit` works across an upgrade
    if reply.starts_with('{')
        && let Ok(old) = connect()
    {
        let _ = (&old).write_all(b"{\"cmd\":\"quit\"}\n");
        let _ = BufReader::new(&old).read_line(&mut reply);
    }
    // gone once it lets go of the lock (it may send a last scrobble first, up to 3s)
    if wait_for(8, lock_free) {
        if say {
            println!("spot quit");
        }
        0
    } else {
        eprintln!("spot: asked it to quit, but it's still running");
        1
    }
}

/// A request to the running player, printing nothing: its reply, if it said yes.
pub fn quiet(args: &[&str]) -> Option<String> {
    let conn = UnixStream::connect(sock_path()).ok()?;
    let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
    (&conn).write_all(format!("{}\n", args.join("\t")).as_bytes()).ok()?;
    let mut lines = BufReader::new(&conn).lines().map_while(Result::ok);
    (lines.next()? == "0").then(|| lines.collect::<Vec<_>>().join("\n"))
}

/// The running player's socket. Err is the exit code, having said why: 3 when it isn't running.
pub(crate) fn connect() -> Result<UnixStream, i32> {
    UnixStream::connect(sock_path()).map_err(|e| {
        use std::io::ErrorKind::*;
        if matches!(e.kind(), NotFound | ConnectionRefused) {
            eprintln!("spot isn't running: `spot start` starts it in the background (or run `spot` in a terminal)");
            3
        } else {
            eprintln!("spot: {}: {e}", sock_path().display());
            1
        }
    })
}
