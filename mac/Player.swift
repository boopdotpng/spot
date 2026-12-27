// What the launcher and the player say to each other: requests over the player's socket
// (~/.cache/spot/sock, answered by src/launch.rs), the levels stream, and the rows that come back.

import AppKit

// MARK: talking to spot

let sockPath = NSHomeDirectory() + "/.cache/spot/sock"

func connectSpot() -> Int32? {
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return nil }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &addr.sun_path) { buf in
        sockPath.utf8CString.withUnsafeBytes { buf.copyMemory(from: UnsafeRawBufferPointer(rebasing: $0.prefix(buf.count - 1))) }
    }
    let ok = withUnsafePointer(to: &addr) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
    }
    guard ok == 0 else {
        close(fd)
        return nil
    }
    return fd
}

/// One request to the running spot: the reply's exit code and text. Code 3: it isn't running.
/// Blocks: call it off the main thread.
func spot(_ args: [String]) -> (Int, String) {
    Demo.on ? Demo.answer(args) : talk(args)
}

func talk(_ args: [String]) -> (Int, String) {
    guard let fd = connectSpot() else { return (3, "spot isn't running") }
    defer { close(fd) }
    let line = Array((args.joined(separator: "\t") + "\n").utf8)
    guard write(fd, line, line.count) == line.count else { return (1, "couldn't ask spot") }
    var data = Data()
    var buf = [UInt8](repeating: 0, count: 65536)
    while true {
        let n = read(fd, &buf, buf.count)
        if n <= 0 { break }
        data.append(buf, count: n)
    }
    let reply = String(decoding: data, as: UTF8.self)
    let (head, rest) = reply.firstIndex(of: "\n").map { (String(reply[..<$0]), String(reply[reply.index(after: $0)...])) } ?? (reply, "")
    guard let code = Int(head) else { return (1, "no answer from spot (an older one? `spot quit`, then start it again)") }
    return (code, rest.trimmingCharacters(in: .newlines))
}

/// Ask spot off the main thread; `done` gets the answer on it.
func ask(_ args: [String], _ done: @escaping @MainActor (Int, String) -> Void = { _, _ in }) {
    DispatchQueue.global(qos: .userInitiated).async {
        let r = spot(args)
        onMain { done(r.0, r.1) }
    }
}

/// Run on the main thread, from any other (a socket's, URLSession's).
func onMain(_ f: @escaping @MainActor () -> Void) {
    DispatchQueue.main.async { MainActor.assumeIsolated(f) }
}

/// Follow `spot watch` for good, calling `changed` per line (a new song, paused, modes…) and
/// when the player comes or goes. While spot isn't running it looks again every few seconds.
func watchPlayer(_ changed: @escaping @Sendable () -> Void) {
    while true {
        if let fd = connectSpot() {
            var buf = [UInt8](repeating: 0, count: 4096)
            if write(fd, "watch\n", 6) == 6 {
                changed()
                while read(fd, &buf, buf.count) > 0 { changed() }
            }
            close(fd)
            changed()
        }
        sleep(3)
    }
}

/// What's sounding: 16 bands low to high and a beat, 20 times a second, for as long as the bar is
/// open. A player too old for it says so once, and isn't asked again until the next open.
final class Levels: @unchecked Sendable {
    private let lock = NSLock()
    private var fd: Int32 = -1
    private var wanted = 0  // bumped by each open and close; a reader of an older one stops

    func open(_ heard: @escaping @MainActor ([Int]) -> Void) {
        close()
        lock.lock()
        let mine = wanted
        lock.unlock()
        Thread.detachNewThread { [self] in
            if Demo.on && !Demo.live {
                while current(mine) {
                    let l = Demo.levels()
                    onMain { heard(l) }
                    usleep(50_000)
                }
                return
            }
            guard let s = connectSpot() else { return }
            lock.lock()
            guard wanted == mine else { lock.unlock(); Darwin.close(s); return }
            fd = s
            lock.unlock()
            defer {
                // closed only here, so `close` never shuts a number that's been handed on
                lock.lock()
                if fd == s { fd = -1 }
                lock.unlock()
                Darwin.close(s)
            }
            let line = "launcher\tlevels\n"
            guard write(s, line, line.utf8.count) == line.utf8.count else { return }
            var text = "", said = false
            var buf = [UInt8](repeating: 0, count: 4096)
            while true {
                let n = read(s, &buf, buf.count)
                if n <= 0 || !current(mine) { return }
                text += String(decoding: buf[..<n], as: UTF8.self)
                var lines = text.components(separatedBy: "\n")
                text = lines.removeLast()
                if !said, !lines.isEmpty {
                    guard lines.removeFirst() == "0" else { return }
                    said = true
                }
                // behind: only the newest matters
                guard let last = lines.last else { continue }
                let l = last.split(separator: "\t").compactMap { Int($0) }
                if l.count >= 17 { onMain { heard(l) } }
            }
        }
    }

    func close() {
        lock.lock()
        wanted += 1
        if fd >= 0 { shutdown(fd, SHUT_RDWR) }
        lock.unlock()
    }

    private func current(_ mine: Int) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return wanted == mine
    }
}

/// `spot start`, when the bar opens with no player: looks where install.sh and cargo put it.
func startSpot() {
    let home = NSHomeDirectory()
    let candidates = ["\(home)/.local/bin/spot", "\(home)/.cargo/bin/spot", "/opt/homebrew/bin/spot", "/usr/local/bin/spot"]
    guard let exe = candidates.first(where: { FileManager.default.isExecutableFile(atPath: $0) }) else { return }
    let p = Process()
    p.executableURL = URL(fileURLWithPath: exe)
    p.arguments = ["start"]
    p.standardOutput = FileHandle.nullDevice
    p.standardError = FileHandle.nullDevice
    try? p.run()
    p.waitUntilExit()
}

// MARK: what it lists

struct Hit {
    let uri, name, sub, cover: String
    let ms: Int
    let explicit: Bool
    let section: String
    let number: Int  // inside an album: the song's track number
    let year: String  // an album's
    var liked: Bool  // a song in Liked Songs
    let editable: Bool  // one of your playlists songs can be added to

    /// A row of `launcher search / songs / lists`: uri, name, subtitle, cover, ms, explicit,
    /// section, track number, year, liked, editable.
    init?(_ line: Substring) {
        let f = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        guard f.count >= 7 else { return nil }
        (uri, name, sub, cover) = (f[0], f[1], f[2], f[3])
        ms = Int(f[4]) ?? 0
        explicit = f[5] == "1"
        section = f[6]
        number = f.count > 7 ? Int(f[7]) ?? 0 : 0
        year = f.count > 8 ? f[8] : ""
        liked = f.count > 9 && f[9] == "1"
        editable = f.count > 10 && f[10] == "1"
    }

    /// An album, playlist or artist: → lists its songs. A song: → lists its album and artists.
    var opens: Bool { uri == "liked" || ["spotify:album:", "spotify:playlist:", "spotify:artist:", "spotify:track:"].contains { uri.hasPrefix($0) } }
    /// A list of songs to play from, rather than a page of other things.
    var list: Bool { uri == "liked" || uri.hasPrefix("spotify:album:") || uri.hasPrefix("spotify:playlist:") }
    var isQueue: Bool { uri == "queue:" }
    var round: Bool { uri.hasPrefix("spotify:artist:") }
    /// Its cover, as Covers knows it: Liked Songs has none of Spotify's, so it gets one of its own.
    var art: String { uri == "liked" ? "liked" : cover }
    /// What it is, in a word.
    var kind: String {
        if isQueue { return "Queue" }
        return switch uri.split(separator: ":").dropFirst().first {
        case "artist": "Artist"
        case "album": "Album"
        case "track": "Song"
        case "episode": "Episode"
        default: section == "Radio" || sub == "Radio" ? "Radio" : "Playlist"
        }
    }
    /// Its subtitle without the kind, which is shown apart: "Song · OneRepublic" is OneRepublic.
    var by: String {
        if let r = sub.range(of: " · "), [kind, "Single", "Compilation"].contains(String(sub[..<r.lowerBound])) { return String(sub[r.upperBound...]) }
        return [kind, "Playlist"].contains(sub) ? "" : sub
    }
    /// A song or an episode: it can be liked (a song) or added to a playlist.
    var song: Bool { isTrack || uri.hasPrefix("spotify:episode:") }
    /// A song, not an episode: it has a radio and can be liked.
    var isTrack: Bool { uri.hasPrefix("spotify:track:") }
}

func rows(_ text: String) -> [Hit] { text.split(separator: "\n").compactMap(Hit.init) }

struct Now {
    var playing: Bool
    let name, artists, uri, cover: String
    var pos, len: Int  // ms
    var shuffle: Bool
    var repeatMode: String
    var liked: Bool
    var volume: Int
    var menubar: Bool
    var at = Date()  // when pos was true

    init?(_ line: String) {
        let f = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        guard f.count >= 9 else { return nil }
        playing = f[0] == "1"
        (name, artists, uri, cover) = (f[1], f[2], f[3], f[4])
        (pos, len) = (Int(f[5]) ?? 0, Int(f[6]) ?? 0)
        shuffle = f[7] == "1"
        repeatMode = f[8]
        liked = f.count > 9 && f[9] == "1"
        volume = f.count > 10 ? (Int(f[10]) ?? 100) : 100
        menubar = f.count > 11 ? f[11] == "1" : true
    }

    /// It as a row, to open its page from.
    var hit: Hit? {
        Hit(Substring([uri, name, artists, cover, "\(len)", "", "", "", "", liked ? "1" : ""].joined(separator: "\t")))
    }

    var ratio: CGFloat {
        guard len > 0 else { return 0 }
        let p = Double(pos) + (playing ? Date().timeIntervalSince(at) * 1000 : 0)
        return CGFloat(min(p / Double(len), 1))
    }
}

/// How well `q` names `name`: 3 exactly, 2 its start, 1 inside it, 0 not at all.
func matchScore(_ q: String, _ name: String) -> Int {
    let (q, n) = (q.lowercased(), name.lowercased())
    if n == q { return 3 }
    if n.hasPrefix(q) { return 2 }
    return n.contains(q) ? 1 : 0
}

/// spotify:track:id as https://open.spotify.com/track/id
func shareLink(_ uri: String) -> String? {
    guard uri.hasPrefix("spotify:") else { return nil }
    return "https://open.spotify.com/" + uri.dropFirst("spotify:".count).replacingOccurrences(of: ":", with: "/")
}

/// Normalize a pasted Spotify web URL or URI if it's a valid track/album/playlist/artist/show/episode link.
func extractSpotifyLink(_ raw: String) -> String? {
    let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    let kinds: Set<String> = ["track", "album", "playlist", "artist", "show", "episode"]
    if s.hasPrefix("spotify:") {
        let parts = s.dropFirst("spotify:".count).split(separator: ":")
        if parts.count >= 2, kinds.contains(String(parts[0])), !parts[1].isEmpty, parts[1].allSatisfy(\.isASCII) {
            return "spotify:\(parts[0]):\(parts[1])"
        }
        return nil
    }
    for prefix in ["https://open.spotify.com/", "http://open.spotify.com/", "open.spotify.com/"] where s.hasPrefix(prefix) {
        let rest = s.dropFirst(prefix.count)
        let parts = rest.split(whereSeparator: { "/?#".contains($0) }).filter { !$0.hasPrefix("intl-") }
        if parts.count >= 2, kinds.contains(String(parts[0])), !parts[1].isEmpty {
            return "spotify:\(parts[0]):\(parts[1])"
        }
    }
    return nil
}

/// Active search prefix pill label and remaining text, if any (`@`, `#`, `a:`, `p:`, `s:`).
func searchFilterInfo(_ q: String) -> (label: String, term: String)? {
    let t = q.trimmingCharacters(in: .whitespacesAndNewlines)
    if t.hasPrefix("@") { return ("Artists", String(t.dropFirst()).trimmingCharacters(in: .whitespaces)) }
    if t.hasPrefix("#") { return ("Playlists", String(t.dropFirst()).trimmingCharacters(in: .whitespaces)) }
    if let colon = t.firstIndex(of: ":") {
        let p = t[..<colon].lowercased()
        let rest = String(t[t.index(after: colon)...]).trimmingCharacters(in: .whitespaces)
        switch p {
        case "a", "album": return ("Albums", rest)
        case "p", "pod", "podcast", "show": return ("Podcasts", rest)
        case "s", "song", "t", "track": return ("Songs", rest)
        case "ar", "artist": return ("Artists", rest)
        case "pl", "playlist": return ("Playlists", rest)
        default: break
        }
    }
    return nil
}

/// Spotify's 64 px copy of a cover, or (`big`) its 300 px one: its urls name the size, an
/// album's in one set of names and an artist's in another.
func sized(_ url: String, big: Bool) -> String {
    let (album, artist) = big ? ("ab67616d00001e02", "ab67616100005174") : ("ab67616d00004851", "ab6761610000f178")
    var u = url
    for s in ["ab67616d0000b273", "ab67616d00001e02", "ab67616d00004851"] { u = u.replacingOccurrences(of: s, with: album) }
    for s in ["ab6761610000e5eb", "ab67616100005174", "ab6761610000f178"] { u = u.replacingOccurrences(of: s, with: artist) }
    if big { u = u.replacingOccurrences(of: "mosaic.scdn.co/60/", with: "mosaic.scdn.co/300/") }  // a playlist's four albums
    return u
}

/// What was on screen before → or ⌘P, to go back to: the rows, the one picked, where it was
/// scrolled, the words in the bar, and (from inside another list) that list's rows before the
/// words found among them.
struct Snapshot {
    var back: [Hit]
    let picked, scroll: Int
    let query: String
    let listed: [Hit]
}

/// ⌘P's mode: the song, which of your lists have it (nil until the player says), and what was
/// on screen before (pages and all), to go back to with esc.
struct Adding {
    let song: Hit
    var has: Set<String>?
    var was: Snapshot
    let pages: [Page]
}

/// What → opened (an album, playlist or artist), and what it was opened from.
struct Page {
    let parent: Hit
    let was: Snapshot
}

/// An action's outcome, said briefly: its words, an SF Symbol, and whether it went wrong.
struct Toast {
    let text, symbol: String
    let bad: Bool
}

/// The first line of the player's answer: an error's gist.
func firstLine(_ text: String) -> String { text.split(separator: "\n").first.map(String.init) ?? text }

func mmss(_ ms: Int) -> String { String(format: "%d:%02d", ms / 60000, ms / 1000 % 60) }
