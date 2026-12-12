// Spot Launcher: ⌥Space from any app opens a Spotlight-style bar on Liquid Glass that searches
// Spotify through the running spot and plays what you pick. Empty, it lists what was played
// lately; typed in, the best match among your playlists comes first, then Spotify's top result,
// songs, an album and an artist. ↑↓ move (⌘↑ ⌘↓ to the first or last row, page up and down a
// screenful), tab jumps to the next section, → opens an album or playlist's songs, an artist's
// popular songs and discography, or a song's album, artists and radio (→ again goes on to one of
// those), ⌘R a song's radio (with no results, what's playing), and typing inside one finds among
// its rows; ← or ⌫ on an empty bar, or esc, goes back to what it was opened from, words and all
// (⌘⌫ all the way home). ⏎ plays, ⌘⏎ queues, ⌘C copies a link (with no results, to what's
// playing), ⌥⌘S shuffle, ⌥⌘R repeat, esc (or ⌘W, ⌘Q) closes. Letters go by what they type, so
// they hold on Dvorak or AZERTY. For a keyboard without media keys: space on an empty bar plays
// or pauses, ⌘← ⌘→ go to the previous or next song, ⌥⌘← ⌥⌘→ seek back or ahead 10 seconds (the
// foot has buttons for the first two too).
//
// Plain AppKit, no SwiftUI: one text field and one view that draws the rest, in the system's
// label colors with vibrancy, the way Apple's own apps sit on glass (covers in a view above it).
// What moves (opening, the progress bar, crossfades) is Core Animation's, never the card redrawn
// over and over. It asks the player over its socket (~/.cache/spot/sock) with `launcher …`
// requests (src/launch.rs).

import AppKit
import Carbon.HIToolbox
import ServiceManagement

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
    var round: Bool { uri.hasPrefix("spotify:artist:") }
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
    let at = Date()  // when pos was true

    init?(_ line: String) {
        let f = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        guard f.count >= 9 else { return nil }
        playing = f[0] == "1"
        (name, artists, uri, cover) = (f[1], f[2], f[3], f[4])
        (pos, len) = (Int(f[5]) ?? 0, Int(f[6]) ?? 0)
        shuffle = f[7] == "1"
        repeatMode = f[8]
        liked = f.count > 9 && f[9] == "1"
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

/// Spotify's 64 px copy of a cover, or (`big`) its 300 px one: its urls name the size, an
/// album's in one set of names and an artist's in another.
func sized(_ url: String, big: Bool) -> String {
    let (album, artist) = big ? ("ab67616d00001e02", "ab67616100005174") : ("ab67616d00004851", "ab6761610000f178")
    var u = url
    for s in ["ab67616d0000b273", "ab67616d00001e02", "ab67616d00004851"] { u = u.replacingOccurrences(of: s, with: album) }
    for s in ["ab6761610000e5eb", "ab67616100005174", "ab6761610000f178"] { u = u.replacingOccurrences(of: s, with: artist) }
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

// MARK: sizes and colors

let width: CGFloat = 540  // the card's; with the height below, about 1.2:1
let margin: CGFloat = 24  // around the card, for its shadow
let barH: CGFloat = 54
let hitH: CGFloat = 38
let footH: CGFloat = 50
let headH: CGFloat = 22
let pageH: CGFloat = 62  // inside an album, playlist or artist: its cover and name, atop the list
let pageArt: CGFloat = 44
let thumb: CGFloat = 28
let height: CGFloat = 492  // the window's, always: it never grows into the bottom of the screen
let listTop = barH + 1 + 4
let room = height - 2 * margin - barH - 12 - footH  // what the list has room for
let recentRows = 12  // on the empty bar: what you played lately (more scroll),
let fillTo = 7       // and your playlists after it, up to this many rows
let corner: CGFloat = 24

// MARK: the window

/// A borderless panel that still takes keys.
final class Panel: NSPanel {
    override var canBecomeKey: Bool { true }
}

/// The field: the bar's words. Arrow keys and the like go to the launcher first.
final class Field: NSTextField {
    override var acceptsFirstResponder: Bool { true }
}

@MainActor
final class Launcher: NSObject, NSApplicationDelegate, NSWindowDelegate, NSTextFieldDelegate {
    var panel: Panel!
    var card: Card!
    var field: Field!
    var hotKey: EventHotKeyRef?
    /// Bumped by each show and hide: a fade out's end that a show overtook leaves it open.
    var fades = 0
    var hiding = false

    // what's listed
    var results: [Hit] = []
    var picked = 0
    var scroll = 0
    var recent: [Hit] = []
    var playlists: [Hit] = []
    /// What → opened, innermost last (an artist, then one of their albums), each with what it
    /// was opened from.
    var pages: [Page] = []
    var inside: Page? { pages.last }
    var topH: CGFloat { header != nil ? pageH : 0 }
    /// ⌘P: the song being added to playlists, while the bar searches your playlists instead.
    var adding: Adding?
    /// Inside a list: all of its rows, while the bar finds among them instead of searching.
    var listed: [Hit] = []
    /// Atop the list: the song being added, or the album, playlist or artist that's open.
    var header: Hit? { adding?.song ?? inside?.parent }
    /// Why the list is empty ("no results", an error), said in its place.
    var note: String?
    /// What an action did ("Added to bops!"), in a pill over the bottom of the list for a moment.
    var toast: Toast?
    var toastGen = 0
    var busy = false
    var generation = 0
    var now: Now?
    var hover: Int?
    let images = NSCache<NSString, NSImage>()
    var loading = Set<String>()

    var query: String { field.stringValue.trimmingCharacters(in: .whitespaces) }
    /// The home page: nothing typed, no page open, what was played lately showing.
    var onHome: Bool { query.isEmpty && inside == nil }
    var snapshot: Snapshot { Snapshot(back: results, picked: picked, scroll: scroll, query: field.stringValue, listed: listed) }

    func applicationDidFinishLaunching(_ n: Notification) {
        // `spot setup` turning the launcher off: no longer a login item, and gone. Opening the
        // app again turns it back on.
        if CommandLine.arguments.contains("--disable") {
            try? SMAppService.mainApp.unregister()
            NSApp.terminate(nil)
            return
        }
        panel = Panel(contentRect: NSRect(x: 0, y: 0, width: width + 2 * margin, height: height),
                      styleMask: [.borderless, .nonactivatingPanel, .fullSizeContentView], backing: .buffered, defer: false)
        panel.isFloatingPanel = true
        panel.level = .modalPanel
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .transient]
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = false  // the window server's is square; the card casts its own
        panel.hidesOnDeactivate = false
        panel.delegate = self
        panel.animationBehavior = .none

        let root = NSView(frame: NSRect(x: 0, y: 0, width: width + 2 * margin, height: height))
        root.wantsLayer = true  // its layer scales a little as the bar opens and closes
        let frame = root.bounds.insetBy(dx: margin, dy: margin)
        // the shadow, under the glass (the glass view clips what it holds)
        let shadow = NSView(frame: frame)
        shadow.wantsLayer = true
        shadow.layer?.shadowPath = CGPath(roundedRect: shadow.bounds, cornerWidth: corner, cornerHeight: corner, transform: nil)
        if #available(macOS 26, *) {
            // glass floats: a soft shadow, its own rim does the rest
            shadow.layer?.shadowOpacity = 0.3
            shadow.layer?.shadowRadius = 22
            shadow.layer?.shadowOffset = CGSize(width: 0, height: -10)
        } else {
            shadow.layer?.shadowOpacity = 1
            shadow.layer?.shadowRadius = 24
            shadow.layer?.shadowOffset = CGSize(width: 0, height: -18)
        }
        root.addSubview(shadow)

        card = Card(frame: NSRect(origin: .zero, size: frame.size))
        card.wantsLayer = true
        card.launcher = self
        field = Field(frame: NSRect(x: 54, y: (barH - 28) / 2, width: frame.width - 54 - 20, height: 28))
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = .systemFont(ofSize: 20, weight: .regular)
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        card.addSubview(field)

        let glass: NSView
        if #available(macOS 26, *) {
            let g = NSGlassEffectView(frame: frame)
            // the system's glass, untinted: the wallpaper shows through, blurred enough for the
            // vibrant label colors to read (clear glass barely blurs; windows behind stay sharp)
            g.style = .regular
            g.cornerRadius = corner
            g.contentView = card
            glass = g
        } else {
            let v = NSVisualEffectView(frame: frame)
            v.material = .hudWindow
            v.blendingMode = .behindWindow
            v.state = .active
            v.wantsLayer = true
            v.layer?.cornerRadius = corner
            v.layer?.masksToBounds = true
            v.addSubview(card)
            glass = v
        }
        root.addSubview(glass)
        panel.contentView = root
        applyColors()

        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, self.panel.isKeyWindow else { return e }
            if self.hiding { return nil }  // fading out: it's closed already
            return self.key(e) ? nil : e
        }
        registerHotKey()
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(spaceChanged), name: NSWorkspace.activeSpaceDidChangeNotification, object: nil)
        DistributedNotificationCenter.default().addObserver(self, selector: #selector(appearanceChanged), name: Notification.Name("AppleInterfaceThemeChangedNotification"), object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(appearanceChanged), name: NSColor.systemColorsDidChangeNotification, object: nil)  // the accent color
        Thread.detachNewThread {
            watchPlayer {
                onMain {
                    guard let me = NSApp.delegate as? Launcher, me.panel.isVisible else { return }
                    me.fetchNow()
                }
            }
        }
        // a login item once installed (a test build elsewhere isn't)
        // (never registered reads as .notFound, not only .notRegistered)
        let login = SMAppService.mainApp
        if Bundle.main.bundlePath.contains("/Applications/"), login.status == .notRegistered || login.status == .notFound {
            do { try login.register() } catch { NSLog("spot launcher: couldn't add the login item (status \(login.status.rawValue)): \(error)") }
        }
        if CommandLine.arguments.contains("--show") { show() }
    }

    /// Opening the app again (`open -a "Spot Launcher"`) opens the bar, as the hotkey does.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        show()
        return false
    }

    var dark: Bool { panel.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua }

    /// The bar's hint: what it searches.
    func setPlaceholder() {
        let hint = adding != nil ? "Add to a playlist…" : inside != nil ? "Find in \(inside?.parent.name ?? "this list")" : "Songs, albums, artists, your playlists"
        field.placeholderAttributedString = NSAttributedString(string: hint,
            attributes: [.foregroundColor: NSColor.placeholderTextColor, .font: NSFont.systemFont(ofSize: 20)])
    }

    func applyColors() {
        field.textColor = .labelColor
        setPlaceholder()
        (field.currentEditor() as? NSTextView)?.insertionPointColor = .labelColor
        card.needsDisplay = true
        card.updateProgress()
    }

    @objc func appearanceChanged() { DispatchQueue.main.async { self.applyColors() } }

    // MARK: hotkey

    func registerHotKey() {
        var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(GetApplicationEventTarget(), { _, _, ctx in
            let me = Unmanaged<Launcher>.fromOpaque(ctx!).takeUnretainedValue()
            MainActor.assumeIsolated { me.panel.isVisible && !me.hiding ? me.hide() : me.show() }
            return noErr
        }, 1, &spec, Unmanaged.passUnretained(self).toOpaque(), nil)
        // `defaults write com.github.boopdotpng.spot.launcher hotkey cmd+shift+space` to change it
        let wanted = UserDefaults.standard.string(forKey: "hotkey") ?? "option+space"
        guard let (code, mods) = parseHotKey(wanted) ?? parseHotKey("option+space") else { return }
        let id = EventHotKeyID(signature: OSType(0x5350_4F54), id: 1)  // 'SPOT'
        let status = RegisterEventHotKey(code, mods, id, GetApplicationEventTarget(), 0, &hotKey)
        if status != noErr { NSLog("spot launcher: couldn't register \(wanted) (\(status)); is something else using it?") }
    }

    // MARK: open and close

    func show() {
        fades += 1
        hiding = false
        reset()
        if !panel.isVisible {
            let (midX, bottom) = home()
            panel.setFrameOrigin(NSPoint(x: midX - panel.frame.width / 2, y: bottom - margin))
            panel.alphaValue = 0
        }
        // keys without activating, like Spotlight: the app underneath stays frontmost
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(field)
        applyColors()
        fetchNow()
        ask(["launcher", "lists"]) { code, text in
            if code == 3 {
                self.note = "starting spot…"
                self.card.needsDisplay = true
                DispatchQueue.global().async {
                    startSpot()
                    onMain { self.note = nil; self.fetchLists(); self.fetchNow() }
                }
                return
            }
            self.gotLists(code, text)
        }
        // in: a quick fade, and the card springs up from a touch smaller (the window's alpha and
        // a layer animation, so nothing is redrawn for it)
        NSAnimationContext.runAnimationGroup { c in
            c.duration = 0.12
            panel.animator().alphaValue = 1
        }
        let pop = CASpringAnimation(keyPath: "transform")
        (pop.mass, pop.stiffness, pop.damping) = (1, 420, 26)
        pop.fromValue = NSValue(caTransform3D: shrunk())
        pop.toValue = NSValue(caTransform3D: CATransform3DIdentity)
        pop.duration = pop.settlingDuration
        panel.contentView?.layer?.add(pop, forKey: "scale")
    }

    /// Fades out (shrinking a touch, the open's spring backwards), then is gone.
    func hide() {
        guard panel.isVisible, !hiding else { return }
        fades += 1
        let g = fades
        hiding = true
        let out = CABasicAnimation(keyPath: "transform")
        out.toValue = NSValue(caTransform3D: shrunk())
        out.duration = 0.1
        out.timingFunction = CAMediaTimingFunction(name: .easeIn)
        (out.fillMode, out.isRemovedOnCompletion) = (.forwards, false)
        panel.contentView?.layer?.add(out, forKey: "scale")
        NSAnimationContext.runAnimationGroup({ c in
            c.duration = 0.1
            panel.animator().alphaValue = 0
        }, completionHandler: {
            MainActor.assumeIsolated {
                guard let me = NSApp.delegate as? Launcher, me.fades == g else { return }
                me.hiding = false
                me.panel.orderOut(nil)
                me.panel.contentView?.layer?.removeAnimation(forKey: "scale")
                me.card.stopProgress()
                me.reset()
            }
        })
    }

    /// The card at 97%, about its middle (a view's layer scales about its corner).
    func shrunk() -> CATransform3D {
        guard let l = panel.contentView?.layer else { return CATransform3DIdentity }
        let (x, y) = (l.bounds.width * (0.5 - l.anchorPoint.x), l.bounds.height * (0.5 - l.anchorPoint.y))
        return CATransform3DTranslate(CATransform3DScale(CATransform3DMakeTranslation(x, y, 0), 0.97, 0.97, 1), -x, -y, 0)
    }

    func reset() {
        generation += 1  // answers on their way are moot
        field.stringValue = ""
        results = recent
        pages = []
        listed = []
        note = nil
        busy = false
        picked = 0
        scroll = 0
        toast = nil
        hover = nil
        adding = nil
        setPlaceholder()
        card.spot = .none
        card.needsDisplay = true
    }

    /// Where it opens: where it was dragged to last, if that's still on a screen, else low and
    /// centered on the screen with the pointer. Its middle and its card's bottom edge.
    func home() -> (CGFloat, CGFloat) {
        let d = UserDefaults.standard
        if d.object(forKey: "midX") != nil {
            let (x, y) = (d.double(forKey: "midX"), d.double(forKey: "bottom"))
            if NSScreen.screens.contains(where: { NSMouseInRect(NSPoint(x: x, y: y + 20), $0.visibleFrame, false) }) { return (x, y) }
        }
        let screen = NSScreen.screens.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) } ?? NSScreen.main!
        let f = screen.visibleFrame
        return (f.midX, max(f.minY + 40, f.midY - (height - 2 * margin) / 2 - 60))
    }

    func windowDidMove(_ n: Notification) {
        guard panel.isVisible else { return }
        UserDefaults.standard.set(panel.frame.midX, forKey: "midX")
        UserDefaults.standard.set(panel.frame.minY + margin, forKey: "bottom")
    }

    func windowDidResignKey(_ n: Notification) { hide() }
    @objc func spaceChanged() { hide() }

    // MARK: the player

    func fetchNow() {
        ask(["launcher", "status"]) { code, text in
            self.now = code == 0 ? Now(text) : nil
            self.card.needsDisplay = true
            self.card.updateProgress()
        }
    }

    func fetchLists() { ask(["launcher", "lists"]) { self.gotLists($0, $1) } }

    func gotLists(_ code: Int, _ text: String) {
        guard code == 0 else { return }
        let all = rows(text)
        playlists = all.filter { $0.section == "Your playlists" }
        // what you played lately (lists, albums, songs); short of a full bar, your playlists
        // after it, so it never opens bare
        recent = Array(all.filter { $0.section == "Recent" }.prefix(recentRows))
        let more = playlists.filter { p in !recent.contains { $0.uri == p.uri } }
        recent += more.prefix(max(0, fillTo - recent.count))
        if onHome {
            results = recent
            picked = min(picked, max(results.count - 1, 0))
            card.needsDisplay = true
        }
    }

    // MARK: searching

    func controlTextDidChange(_ n: Notification) {
        if adding != nil { filterAdding() } else if inside != nil { filterList() } else { search() }
    }

    /// Search as you type: waits a moment for typing to stop and drops answers to older words.
    /// Your playlist that matches shows at once; Spotify's results after.
    func search() {
        generation += 1
        let g = generation, q = query
        pages = []
        note = nil
        picked = 0
        scroll = 0
        if q.isEmpty {
            results = recent
            busy = false
            card.needsDisplay = true
            return
        }
        results = matching(q)
        busy = true
        card.needsDisplay = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.14) {
            guard self.generation == g else { return }
            ask(["launcher", "search", q]) { code, text in
                guard self.generation == g else { return }
                self.busy = false
                let keep = self.results.indices.contains(self.picked) ? self.results[self.picked].uri : nil
                let remote = code == 0 ? rows(text) : []
                self.note = code == 0 ? nil : text
                self.results = self.matching(q) + remote
                if self.results.isEmpty && self.note == nil { self.note = "no results" }
                self.scroll = 0
                self.pick(keep.flatMap { u in self.results.firstIndex { $0.uri == u } } ?? 0)
            }
        }
    }

    /// The one of your playlists the words name best.
    func matching(_ q: String) -> [Hit] {
        let scored = playlists.map { (matchScore(q, $0.name), $0) }.filter { $0.0 > 0 }
        return scored.max { $0.0 < $1.0 }.map { [$0.1] } ?? []
    }

    // MARK: moving about

    /// The rows on screen from row `from`, as many as fit: each one's index, and whether it
    /// starts a section (has a title).
    func shown(from: Int? = nil) -> [(Int, Bool)] {
        let from = from ?? scroll
        var used: CGFloat = topH
        var out: [(Int, Bool)] = []
        for i in results.indices where i >= from {
            let s = results[i].section
            let titled = !s.isEmpty && (i == from || results[i - 1].section != s)
            used += hitH + (titled ? headH : 0)
            if used > room + 0.5 && !out.isEmpty { break }
            out.append((i, titled))
        }
        return out
    }

    func pick(_ i: Int) {
        picked = i
        if i < scroll { scroll = i }
        while scroll < i, let last = shown().last?.0, last < i { scroll += 1 }
        card.needsDisplay = true
    }

    /// The wheel: the list `by` rows down (up when -), the picked row left where it is. False
    /// when it was already at that end.
    func scrollRows(by n: Int) -> Bool {
        // the furthest down: where the last row just shows
        var most = scroll
        while let last = shown(from: most).last?.0, last < results.count - 1 { most += 1 }
        while most > 0, shown(from: most - 1).last?.0 == results.count - 1 { most -= 1 }
        let to = max(0, min(scroll + n, most))
        guard to != scroll else { return false }
        scroll = to
        card.needsDisplay = true
        return true
    }

    /// tab: the first row of the next section (⇧: of this one, or the one before).
    func nextSection(back: Bool) {
        let starts = results.indices.filter { $0 == 0 || results[$0 - 1].section != results[$0].section }
        guard !starts.isEmpty else { return }
        pick(back ? starts.last { $0 < picked } ?? starts.last! : starts.first { $0 > picked } ?? 0)
    }

    /// →: the picked album, playlist or artist's page, in place, the bar emptied to find in it.
    func openPicked() -> Bool {
        guard adding == nil, results.indices.contains(picked), results[picked].opens else { return false }
        open(results[picked])
        return true
    }

    /// ⌘R: the radio of the picked song (as ⌘L picks it: on the home page, what's playing),
    /// opened as a page of its songs; ⏎ on one plays the radio from there.
    func openRadio(row: Bool = false) {
        guard adding == nil, let t = target(row: row) else { return }
        guard t.uri.hasPrefix("spotify:track:") else { return say("Episodes have no radio", "antenna.radiowaves.left.and.right.slash", bad: true) }
        generation += 1
        let g = generation
        ask(["launcher", "radio", t.uri, t.cover]) { code, text in
            guard self.generation == g else { return }
            if code == 0, let station = rows(text).first {
                self.open(station)
            } else if code == 0 {
                self.say("No radio for this song", "exclamationmark.triangle.fill", bad: true)
            } else {
                self.fail(text)
            }
        }
    }

    /// `h`'s page (an album, playlist or artist's songs, or a song's album, artists and radio),
    /// in place, the bar emptied to find in it.
    func open(_ h: Hit) {
        generation += 1
        let g = generation
        // from a song's page to its album: that song picked there
        let song = inside.map(\.parent).flatMap { $0.isTrack ? $0.uri : nil }
        pages.append(Page(parent: h, was: snapshot))
        (results, listed) = ([], [])
        field.stringValue = ""
        setPlaceholder()
        (picked, scroll, note, busy) = (0, 0, nil, true)
        card.needsDisplay = true
        ask(["launcher", h.isTrack ? "song" : "songs", h.uri]) { code, text in
            guard self.generation == g, self.inside != nil else { return }
            self.busy = false
            if code == 0 {
                self.listed = rows(text)
                self.filterList()  // what was typed while it came
                if let song, let i = self.results.firstIndex(where: { $0.uri == song }) { self.pick(i) }
            } else {
                self.note = text
            }
            self.card.needsDisplay = true
        }
    }

    /// ←, ⌫ or esc inside: back to what it was opened from, with the words that were in the bar.
    func goBack() -> Bool {
        if stopAdding() { return true }
        guard let p = pages.popLast() else { return false }
        restore(p.was)
        return true
    }

    /// Back to what was on screen (from a page, or from adding).
    func restore(_ s: Snapshot) {
        generation += 1
        (results, listed, picked, scroll, note, busy) = (s.back, s.listed, s.picked, s.scroll, nil, false)
        field.stringValue = s.query
        setPlaceholder()
        card.needsDisplay = true
    }

    /// ⌘⌫: out of every page (and adding), to the empty bar.
    func goHome() -> Bool {
        guard adding != nil || !pages.isEmpty else { return false }
        reset()
        return true
    }

    /// Inside a list: its rows that have every typed word in their name or subtitle (artists).
    /// Emptied, the song that was picked stays picked.
    func filterList() {
        guard !busy else { return }
        // a page that came back empty says so (an error that came instead stays)
        guard !listed.isEmpty else {
            if note == nil { note = "no songs" }
            card.needsDisplay = true
            return
        }
        let words = query.lowercased().split(separator: " ")
        let keep = results.indices.contains(picked) ? results[picked].uri : nil
        results = words.isEmpty ? listed : listed.filter { h in
            let hay = "\(h.name) \(h.sub)".lowercased()
            return words.allSatisfy { hay.contains($0) }
        }
        note = results.isEmpty ? "no songs match" : nil
        scroll = 0
        pick(words.isEmpty ? keep.flatMap { u in results.firstIndex { $0.uri == u } } ?? 0 : 0)
        card.needsDisplay = true
    }

    // MARK: doing

    /// Play (or queue) the picked result, then get out of the way. Typed faster than the results
    /// came: the bar closes at once and the first result plays once it's found.
    func choose(queue: Bool) {
        if adding != nil { return addPicked() }
        let local = results.indices.contains(picked) && results[picked].section == "Your playlists"
        if inside == nil && ((busy && !local) || results.isEmpty) {
            let q = query
            guard !q.isEmpty else { return }
            hide()
            ask(["launcher", "search", q]) { code, text in
                guard code == 0, let first = rows(text).first else { return }
                ask(["launcher", queue ? "queue" : "play", first.uri])
            }
            return
        }
        guard results.indices.contains(picked) else { return }
        let uri = results[picked].uri
        // a song inside an album or playlist plays it from there on; an artist's, on its own
        let from = inside.map(\.parent).flatMap { $0.list && !queue && results[picked].isTrack ? $0.uri : nil }
        let args = queue ? ["launcher", "queue", uri] : from.map { ["launcher", "from", $0, uri] } ?? ["launcher", "play", uri]
        ask(args) { code, text in
            if code == 0 {
                self.hide()
            } else {
                self.fail(text)
            }
        }
    }

    /// ⌘C: the link to what's playing on the home page (empty search, recents showing),
    /// otherwise to the picked result. A row's menu passes `row` to copy that row's link.
    func copyLink(row: Bool = false) {
        let uri = (row || !onHome) && results.indices.contains(picked) ? results[picked].uri : now?.uri
        guard let link = uri.flatMap(shareLink) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        say("Link copied", "link")
    }

    /// Something went wrong: the first line of the player's answer, in a red toast.
    func fail(_ text: String) { say(firstLine(text), "exclamationmark.triangle.fill", bad: true) }

    /// Show a toast; it goes by itself (an error stays a little longer). Two redraws, no animation.
    func say(_ text: String, _ symbol: String, bad: Bool = false) {
        toastGen += 1
        let g = toastGen
        toast = Toast(text: text, symbol: symbol, bad: bad)
        card.needsDisplay = true
        DispatchQueue.main.asyncAfter(deadline: .now() + (bad ? 3 : 1.6)) {
            guard self.toastGen == g else { return }
            self.toast = nil
            self.card.needsDisplay = true
        }
    }

    // MARK: liking, and adding to playlists

    /// The song ⌘L and ⌘P act on: like ⌘C, what's playing on the home page (empty search,
    /// recents showing), otherwise the picked row if it's a song, else what's playing. `row`: a
    /// row's menu, for that row; `playing`: what's playing regardless, for the foot's heart. Its
    /// uri, name and whether it's liked.
    func target(row: Bool = false, playing: Bool = false) -> (uri: String, name: String, liked: Bool, cover: String)? {
        if !playing, row || !onHome, results.indices.contains(picked), results[picked].song {
            let h = results[picked]
            return (h.uri, h.name, h.liked, h.cover)
        }
        return now.map { ($0.uri, $0.name, $0.liked, $0.cover) }
    }

    /// Every copy of the song on screen (and what's playing) shown liked or not.
    func markLiked(_ uri: String, _ on: Bool) {
        for i in results.indices where results[i].uri == uri { results[i].liked = on }
        for i in adding?.was.back.indices ?? 0..<0 where adding!.was.back[i].uri == uri { adding!.was.back[i].liked = on }
        for i in listed.indices where listed[i].uri == uri { listed[i].liked = on }
        if now?.uri == uri { now?.liked = on }
        card.needsDisplay = true
        card.syncButtons()
    }

    /// ⌘L, or the foot's heart: like the song, or unlike it. Shown at once; put back if Spotify
    /// says no.
    func toggleLike(row: Bool = false, playing: Bool = false) {
        // adding to playlists: Liked Songs is one of the rows
        if !playing, adding != nil {
            if let r = results.firstIndex(where: { $0.uri == "liked" }) {
                pick(r)
                addPicked()
            }
            return
        }
        guard let t = target(row: row, playing: playing) else { return }
        guard t.uri.hasPrefix("spotify:track:") else { return say("Episodes can't be liked", "heart.slash", bad: true) }
        let on = !t.liked
        markLiked(t.uri, on)
        if now?.uri == t.uri { card.pulse("like") }
        ask([on ? "add" : "remove", "liked", t.uri]) { code, text in
            if code == 0 {
                self.say(on ? "Added to Liked Songs" : "Removed from Liked Songs", on ? "heart.fill" : "heart.slash")
            } else {
                self.markLiked(t.uri, !on)
                self.fail(text)
            }
        }
    }

    /// ⌘P (or Add to Playlist): the bar turns to your playlists for the song, each ✓ once the
    /// player has said which have it. ⌘P again, or esc, goes back.
    func startAdding(row: Bool = false) {
        if stopAdding() { return }
        guard let t = target(row: row) else { return }
        let line = [t.uri, t.name, t.uri.hasPrefix("spotify:episode:") ? "Add to a playlist" : "Add to Liked Songs or a playlist", t.cover, "0", "", ""].joined(separator: "\t")
        guard var song = Hit(Substring(line)) else { return }
        song.liked = t.liked
        generation += 1  // searches and pages on their way are moot
        adding = Adding(song: song, has: nil, was: snapshot, pages: pages)
        (pages, listed, busy, note) = ([], [], false, nil)
        field.stringValue = ""
        setPlaceholder()
        filterAdding()
        ask(["launcher", "has", t.uri]) { code, text in
            guard self.adding?.song.uri == t.uri else { return }
            self.adding?.has = code == 0 ? Set(text.split(separator: "\n").map(String.init)) : []
            self.card.needsDisplay = true
        }
    }

    /// Back from adding to what was on screen; false if it wasn't adding.
    func stopAdding() -> Bool {
        guard let a = adding else { return false }
        adding = nil
        pages = a.pages
        restore(a.was)
        return true
    }

    /// The lists the song can go in that the words name, best first (Liked Songs first when
    /// nothing's typed; not for an episode).
    func filterAdding() {
        guard let a = adding else { return }
        let q = query
        let lists = playlists.filter { $0.editable && ($0.uri != "liked" || !a.song.uri.hasPrefix("spotify:episode:")) }
        results = q.isEmpty ? lists : lists.map { (matchScore(q, $0.name), $0) }.filter { $0.0 > 0 }.sorted { $0.0 > $1.0 }.map(\.1)
        (picked, scroll) = (0, 0)
        note = results.isEmpty ? "no playlist matches" : nil
        card.needsDisplay = true
    }

    /// ⏎ while adding: the song into the picked list, or out of it if it's there (✓). Shown at
    /// once, put back if Spotify says no; it stays open for the next.
    func addPicked() {
        guard let a = adding, results.indices.contains(picked) else { return }
        let p = results[picked], uri = a.song.uri
        let had = a.has?.contains(p.uri) ?? false
        let liked = p.uri == "liked"
        setHas(p.uri, !had)
        if liked { markLiked(uri, !had) }
        ask([had ? "remove" : "add", p.uri, uri]) { code, text in
            if code != 0 {
                self.setHas(p.uri, had)
                if liked { self.markLiked(uri, had) }
                self.fail(text)
            } else if !had && text.hasPrefix("was in") {
                self.say("Already in \(p.name)", "checkmark.circle")
            } else if had {
                self.say("Removed from \(p.name)", liked ? "heart.slash" : "minus.circle")
            } else {
                self.say("Added to \(p.name)", liked ? "heart.fill" : "text.badge.plus")
            }
        }
    }

    func setHas(_ list: String, _ on: Bool) {
        guard adding != nil else { return }
        var h = adding!.has ?? []
        if on { h.insert(list) } else { h.remove(list) }
        adding!.has = h
        card.needsDisplay = true
    }

    func toggleShuffle() { setMode("shuffle") { $0.shuffle.toggle(); return $0.shuffle ? "on" : "off" } }
    func cycleRepeat() { setMode("repeat") { $0.repeatMode = ["off": "all", "all": "one"][$0.repeatMode] ?? "off"; return $0.repeatMode } }

    /// Shuffle or repeat, changed on screen at once: `change` changes what's playing and says
    /// the new setting, which the player is then told.
    func setMode(_ mode: String, _ change: (inout Now) -> String) {
        guard var n = now else { return }
        let to = change(&n)
        now = n
        card.needsDisplay = true
        card.syncButtons()
        card.pulse(mode)
        ask(["set", "\(mode)=\(to)"])
    }

    func togglePlay() {
        guard var n = now else { return }
        let paused = n.playing
        // flip the button now (its symbol morphs); the player's answer settles it
        n.playing.toggle()
        now = n
        card.syncButtons()
        ask(["set", "paused=\(paused ? "yes" : "no")"]) { _, _ in self.fetchNow() }
    }

    /// The previous (-1) or next (1) song.
    func skip(_ by: Int) {
        guard now != nil else { return }
        card.pulse(by < 0 ? "prev" : "next")
        ask([by < 0 ? "prev" : "next"]) { _, _ in self.fetchNow() }
    }

    /// Back or ahead `secs` seconds in the song.
    func seek(_ secs: Int) {
        guard now != nil else { return }
        ask(["set", "seek=\(secs < 0 ? "-" : "+")\(abs(secs))"]) { _, _ in self.fetchNow() }
    }

    // MARK: keys

    /// What the field doesn't type: arrows, return, tab, escape, and the shortcuts.
    func key(_ e: NSEvent) -> Bool {
        let m = e.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let (cmd, ctrl, opt, shift) = (m.contains(.command), m.contains(.control), m.contains(.option), m.contains(.shift))
        let editor = field.currentEditor() as? NSTextView
        let caretAtEnd = editor.map { $0.selectedRange.length == 0 && $0.selectedRange.location == ($0.string as NSString).length } ?? true
        let n = results.count
        // letters by what they type, not where they sit, so ⌘L is ⌘L on Dvorak or AZERTY too
        // (with ⌘ the layout's own letters come through, ⌥ and ⇧ aside)
        if cmd || ctrl, let c = e.charactersIgnoringModifiers?.lowercased() {
            switch c {
            case "n" where ctrl && n > 0, "p" where ctrl && n > 0: move(c == "n" ? 1 : -1); return true
            case "s" where cmd && opt: toggleShuffle(); return true
            case "r" where cmd && opt: cycleRepeat(); return true
            case "l" where cmd: toggleLike(); return true
            case "p" where cmd: startAdding(); return true
            case "r" where cmd: openRadio(); return true
            case "c" where cmd && (editor?.selectedRange.length ?? 0) == 0: copyLink(); return true
            // the app stays running: quitting would take ⌥Space with it
            case "q" where cmd, "w" where cmd: hide(); return true
            default: break
            }
        }
        let code = Int(e.keyCode)
        switch code {
        // inside a list, esc first empties what finds in it
        case kVK_Escape where inside != nil && adding == nil && !field.stringValue.isEmpty: field.stringValue = ""; filterList()
        case kVK_Escape: if !goBack() { hide() }
        case kVK_Delete where cmd: return goHome()
        case kVK_Delete where field.stringValue.isEmpty && inside != nil && adding == nil: return goBack()
        case kVK_UpArrow where cmd && n > 0, kVK_DownArrow where cmd && n > 0: pick(code == kVK_UpArrow ? 0 : n - 1)
        case kVK_UpArrow where n > 0, kVK_DownArrow where n > 0: move(code == kVK_UpArrow ? -1 : 1)
        case kVK_PageUp where n > 0, kVK_PageDown where n > 0: page(code == kVK_PageUp ? -1 : 1)
        case kVK_Return, kVK_ANSI_KeypadEnter: choose(queue: cmd)
        case kVK_Tab: nextSection(back: shift)
        case kVK_Space where field.stringValue.isEmpty && !cmd && !ctrl: togglePlay()
        case kVK_LeftArrow where cmd && opt, kVK_RightArrow where cmd && opt: seek(code == kVK_LeftArrow ? -10 : 10)
        case kVK_LeftArrow where cmd && !shift, kVK_RightArrow where cmd && !shift: skip(code == kVK_LeftArrow ? -1 : 1)
        case kVK_RightArrow where caretAtEnd && !shift: return openPicked()
        case kVK_LeftArrow where inside != nil && adding == nil && field.stringValue.isEmpty: return goBack()
        default: return false
        }
        return true
    }

    /// ↑↓: the row before or after, round from one end to the other.
    func move(_ by: Int) { pick((picked + by + results.count) % results.count) }

    /// Page up or down: a screenful of rows on, stopping at the ends.
    func page(_ dir: Int) {
        let step = max(shown().count - 1, 1)
        pick(max(0, min(picked + dir * step, results.count - 1)))
    }

    // MARK: covers

    /// A cover at `size` points: Spotify's 64 px copy for a row's, its 300 px one for bigger.
    func image(_ url: String, size: CGFloat = thumb) -> NSImage? {
        guard !url.isEmpty else { return nil }
        let u = sized(url, big: size > thumb)
        let key = "\(u)#\(size)"
        if let i = images.object(forKey: key as NSString) { return i }
        if !loading.contains(key), let url = URL(string: u) {
            loading.insert(key)
            URLSession.shared.dataTask(with: url) { data, _, _ in
                // decoded once, at the size it's drawn (2x), so the cache holds small bitmaps
                let img = data.flatMap(NSImage.init(data:)).map { downsized($0, to: size * 2) }
                onMain {
                    guard let me = NSApp.delegate as? Launcher else { return }
                    me.loading.remove(key)
                    if let img { me.images.setObject(img, forKey: key as NSString) }
                    fade(me.card.art, 0.15)  // the cover in over its stand-in
                    me.card.needsDisplay = true
                }
            }.resume()
        }
        return nil
    }
}

func downsized(_ img: NSImage, to px: CGFloat) -> NSImage {
    guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(px), pixelsHigh: Int(px), bitsPerSample: 8, samplesPerPixel: 4,
                                     hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return img }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    img.draw(in: NSRect(x: 0, y: 0, width: px, height: px))
    NSGraphicsContext.restoreGraphicsState()
    let out = NSImage(size: NSSize(width: px / 2, height: px / 2))
    out.addRepresentation(rep)
    return out
}

/// What the view draws next crossfades in over what it showed: Core Animation's, between two
/// renderings, so the view is drawn once all the same. Only for `Art` (covers): on the vibrant
/// card the renderings lose the glass, and it goes a flat dark gray while it fades.
@MainActor
func fade(_ v: NSView, _ secs: CFTimeInterval) {
    let t = CATransition()
    t.type = .fade
    t.duration = secs
    v.layer?.add(t, forKey: kCATransition)
}

// MARK: drawing

/// Everything in the card but the field: the results, a note, what's playing at the foot. Its
/// words and shapes are vibrant (blended into the glass); covers and the accent go in `art`.
final class Card: NSView {
    weak var launcher: Launcher!
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override var allowsVibrancy: Bool { true }
    // (on a layer-backed view needsDisplay reads back false, so no `if needsDisplay` here)
    override var needsDisplay: Bool { didSet { art?.needsDisplay = true } }

    /// How far through the song it is, along the foot's bottom edge: `bar` in the `progress`
    /// strip, run to its end by Core Animation (the card redrawn twice a second for it kept
    /// ~100 MB of the window server's buffers in use).
    let progress = NSView()
    let bar = CALayer()
    var art: Art!
    /// The foot's buttons, as image views so SF Symbols' own effects animate them (Core
    /// Animation runs those; the card isn't redrawn).
    var glyphs: [String: Glyph] = [:]

    override init(frame: NSRect) {
        super.init(frame: frame)
        art = Art(frame: bounds)
        art.card = self
        art.wantsLayer = true
        art.autoresizingMask = [.width, .height]
        addSubview(art)
        // layer-hosting (its layer ours, there at once) so `bar` can go in it
        progress.layer = CALayer()
        progress.wantsLayer = true
        art.addSubview(progress)
        bar.anchorPoint = .zero  // it grows rightward from the strip's left end
        progress.layer?.addSublayer(bar)
        for (r, k) in buttons {
            let g = Glyph(frame: r)
            g.imageScaling = .scaleNone
            g.imageAlignment = .alignCenter
            g.autoresizingMask = [.minXMargin, .minYMargin]
            g.isHidden = true
            addSubview(g, positioned: .below, relativeTo: art)
            glyphs[k] = g
        }
    }

    /// Each button's symbol and color for what's playing. A changed symbol (play to pause,
    /// repeat to repeat one) morphs into the new one.
    func syncButtons() {
        guard let l = launcher else { return }
        for (k, g) in glyphs {
            guard let n = l.now else { g.isHidden = true; continue }
            g.isHidden = false
            let (name, lit) = switch k {
            case "shuffle": ("shuffle", n.shuffle)
            case "repeat": (n.repeatMode == "one" ? "repeat.1" : "repeat", n.repeatMode != "off")
            case "next": ("forward.fill", true)
            case "prev": ("backward.fill", true)
            case "like": (n.liked ? "heart.fill" : "heart", n.liked)
            default: (n.playing ? "pause.fill" : "play.fill", true)
            }
            g.contentTintColor = lit ? .labelColor : .secondaryLabelColor
            guard name != g.name else { continue }
            let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 14, weight: .semibold))
            if g.name == nil {
                g.image = img
            } else if let img {
                g.setSymbolImage(img, contentTransition: .replace.downUp)
            }
            g.name = name
        }
    }

    /// A little flourish on a button when it's pressed (by click or key): the arrows nudge
    /// the way they point, repeat spins, shuffle hops.
    func pulse(_ k: String) {
        guard let g = glyphs[k], !g.isHidden else { return }
        if #available(macOS 15, *) {
            switch k {
            case "next": g.addSymbolEffect(.wiggle.right.byLayer, options: .nonRepeating); return
            case "prev": g.addSymbolEffect(.wiggle.left.byLayer, options: .nonRepeating); return
            case "repeat" where g.name == "repeat": g.addSymbolEffect(.rotate.byLayer, options: .nonRepeating); return
            default: break
            }
        }
        if k == "repeat" && g.name != "repeat" { return }  // repeat one morphs in; that's enough
        g.addSymbolEffect(.bounce.byLayer, options: .nonRepeating)
    }
    required init?(coder: NSCoder) { fatalError() }

    /// The progress bar where the song is now, and (playing) a linear run from there to the full
    /// width over what's left of it. Paused, it stands still; a seek or a new song starts it over.
    func updateProgress() {
        guard let l = launcher else { return }
        let f = footRect
        progress.isHidden = l.now == nil
        progress.frame = NSRect(x: 0, y: f.maxY - 2, width: f.width, height: 2)
        let at = (f.width * (l.now?.ratio ?? 0)).rounded()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        art.effectiveAppearance.performAsCurrentDrawingAppearance { bar.backgroundColor = NSColor.controlAccentColor.cgColor }
        bar.removeAnimation(forKey: "run")
        bar.position = .zero
        bar.bounds = CGRect(x: 0, y: 0, width: at, height: 2)
        if let n = l.now, n.playing, n.len > 0, at < f.width {
            let run = CABasicAnimation(keyPath: "bounds.size.width")
            (run.fromValue, run.toValue) = (at, f.width)
            run.duration = Double(n.len) / 1000 * Double(1 - at / f.width)
            run.timingFunction = CAMediaTimingFunction(name: .linear)
            bar.bounds.size.width = f.width  // where it ends up
            bar.add(run, forKey: "run")
        }
        CATransaction.commit()
        syncButtons()
    }

    /// Closed: the bar stops running (the next open starts it again).
    func stopProgress() { bar.removeAnimation(forKey: "run") }

    var footRect: NSRect { NSRect(x: 0, y: bounds.height - footH, width: bounds.width, height: footH) }
    var buttons: [(NSRect, String)] {
        let f = footRect
        return ["repeat", "next", "play", "prev", "shuffle", "like"].enumerated().map { i, k in (NSRect(x: f.maxX - 20 - 30 * CGFloat(i + 1) - 4 * CGFloat(i), y: f.midY - 15, width: 30, height: 30), k) }
    }

    /// Where each row on screen is drawn.
    func rowRects() -> [(Int, Bool, NSRect)] {
        guard let l = launcher else { return [] }
        var y = listTop + l.topH
        return l.shown().map { i, titled in
            if titled { y += headH }
            defer { y += hitH }
            return (i, titled, NSRect(x: 8, y: y, width: bounds.width - 16, height: hitH))
        }
    }

    /// What's under the mouse: a row's cover (plays it), its › (opens it), the rest of it, or
    /// the page's header (back).
    enum Spot: Equatable { case none, row(Int), cover(Int), open(Int), back }
    var spot: Spot = .none

    /// Inside an album: rows show their track numbers where covers go.
    var numbered: Bool { launcher?.inside?.parent.uri.hasPrefix("spotify:album:") ?? false }

    func thumbRect(_ r: NSRect) -> NSRect { NSRect(x: r.minX + 12, y: r.midY - thumb / 2, width: thumb, height: thumb) }
    func chevronRect(_ r: NSRect) -> NSRect { NSRect(x: r.maxX - 30, y: r.minY, width: 30, height: r.height) }

    func spot(at p: NSPoint) -> Spot {
        guard let l = launcher else { return .none }
        if let (i, _, r) = rowRects().first(where: { NSMouseInRect(p, $0.2, true) }) {
            if l.adding != nil { return .row(i) }  // a whole row adds to that list
            if !numbered && NSMouseInRect(p, thumbRect(r).insetBy(dx: -6, dy: -4), true) { return .cover(i) }
            if l.results[i].opens && NSMouseInRect(p, chevronRect(r), true) { return .open(i) }
            return .row(i)
        }
        if l.header != nil && p.y >= listTop && p.y < listTop + l.topH { return .back }
        return .none
    }

    func hoverRow(_ s: Spot) -> Int? {
        switch s {
        case .row(let i), .cover(let i), .open(let i): i
        default: nil
        }
    }

    /// Where the mouse is now, after a move or a scroll moved the rows under it.
    func trackMouse(_ p: NSPoint? = nil) {
        guard let w = window, let l = launcher else { return }
        let s = spot(at: p ?? convert(w.mouseLocationOutsideOfEventStream, from: nil))
        guard s != spot else { return }
        spot = s
        l.hover = hoverRow(s)
        needsDisplay = true
        (s == .none ? NSCursor.arrow : NSCursor.pointingHand).set()
    }

    override func updateTrackingAreas() {
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with e: NSEvent) { trackMouse(convert(e.locationInWindow, from: nil)) }

    override func mouseExited(with e: NSEvent) {
        spot = .none
        launcher.hover = nil
        NSCursor.arrow.set()
        needsDisplay = true
    }

    /// A click does what the keys would: a song plays (⌘: queues), an album, playlist or artist
    /// opens (→), its cover plays it whole (⏎), and the page's header goes back (←).
    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        let queue = e.modifierFlags.contains(.command)
        if e.modifierFlags.contains(.control), let m = menu(for: e) {
            NSMenu.popUpContextMenu(m, with: e, for: self)
            return
        }
        let s = spot(at: p)
        // the second click of a double click lands on what the first one opened: leave it be
        if e.clickCount > 1, s != .none { return }
        switch s {
        case .cover(let i):
            launcher.pick(i)
            launcher.choose(queue: queue)
        case .open(let i):
            launcher.pick(i)
            _ = launcher.openPicked()
            trackMouse(p)
        case .row(let i) where launcher.adding != nil:
            launcher.pick(i)
            launcher.addPicked()
        case .row(let i):
            launcher.pick(i)
            let h = launcher.results[i]
            if h.opens && !h.isTrack && !queue {
                _ = launcher.openPicked()
                trackMouse(p)
            } else {
                launcher.choose(queue: queue)
            }
        case .back:
            _ = launcher.goBack()
            trackMouse(p)
        case .none:
            if let (_, k) = buttons.first(where: { NSMouseInRect(p, $0.0, true) }), launcher.now != nil {
                switch k {
                case "shuffle": launcher.toggleShuffle()
                case "repeat": launcher.cycleRepeat()
                case "next": launcher.skip(1)
                case "prev": launcher.skip(-1)
                case "like": launcher.toggleLike(playing: true)
                default: launcher.togglePlay()
                }
            } else {
                window?.performDrag(with: e)  // anywhere else moves it; it opens there next time
            }
        }
    }

    /// The mouse's back button: back, like ←.
    override func otherMouseDown(with e: NSEvent) {
        if e.buttonNumber == 3, launcher.goBack() { trackMouse() }
    }

    /// A right click on a row: everything that can be done with it.
    override func menu(for e: NSEvent) -> NSMenu? {
        guard launcher.adding == nil, let i = hoverRow(spot(at: convert(e.locationInWindow, from: nil))) else { return nil }
        let l = launcher!
        l.pick(i)
        let h = l.results[i]
        let m = NSMenu()
        func add(_ title: String, _ symbol: String, _ key: String = "", _ mods: NSEvent.ModifierFlags = [], _ run: @escaping () -> Void) {
            let item = MenuItem(title: title, run: run)
            item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
            item.keyEquivalent = key
            item.keyEquivalentModifierMask = mods
            m.addItem(item)
        }
        add("Play", "play.fill", "\r") { l.choose(queue: false) }
        add("Add to Queue", "text.line.last.and.arrowtriangle.forward", "\r", .command) { l.choose(queue: true) }
        if h.song {
            m.addItem(.separator())
            if h.isTrack {
                add(h.liked ? "Remove from Liked Songs" : "Add to Liked Songs", h.liked ? "heart.slash" : "heart", "l", .command) { l.toggleLike(row: true) }
            }
            add("Add to Playlist…", "text.badge.plus", "p", .command) { l.startAdding(row: true) }
            if h.isTrack {
                add("Go to Song Radio", "dot.radiowaves.left.and.right", "r", .command) { l.openRadio(row: true) }
            }
        }
        if h.opens {
            add(h.isTrack ? "Album, Artists and Radio" : "Open", "chevron.right", String(UnicodeScalar(NSRightArrowFunctionKey)!)) {
                _ = l.openPicked()
                self.trackMouse()
            }
        }
        if shareLink(h.uri) != nil {
            m.addItem(.separator())
            add("Copy Link", "link", "c", .command) { l.copyLink(row: true) }
        }
        return m
    }

    /// Two fingers or the wheel scroll the list a row at a time; two fingers across, to the
    /// right, go back (as in Safari).
    var scrolled: CGFloat = 0
    var across: CGFloat = 0
    var swiped = false

    override func scrollWheel(with e: NSEvent) {
        guard let l = launcher else { return }
        if e.phase == .began { (across, scrolled, swiped) = (0, 0, false) }
        if e.momentumPhase != [] && swiped { return }  // the coast after a swipe goes nowhere
        if e.hasPreciseScrollingDeltas && e.momentumPhase == [] {
            // fingers to the right are + however scrolling is set
            across += e.isDirectionInvertedFromDevice ? e.scrollingDeltaX : -e.scrollingDeltaX
            if !swiped && across > 70 && abs(across) > 2 * abs(scrolled) + 20 {
                swiped = true
                scrolled = 0
                if l.goBack() { trackMouse() }
                return
            }
            if swiped { return }
        }
        let step = e.hasPreciseScrollingDeltas ? hitH : 1
        scrolled += e.scrollingDeltaY
        let rows = Int((scrolled / step).rounded(.towardZero))
        guard rows != 0 else { return }
        scrolled -= CGFloat(rows) * step
        if l.scrollRows(by: -rows) { trackMouse() }
    }

    override func draw(_ dirty: NSRect) {
        guard let l = launcher else { return }
        let text = NSColor.labelColor

        // the bar's magnifier, lit while a search is on its way
        let mag = symbol("magnifyingglass", 18, .medium, l.busy ? text : .secondaryLabelColor)
        drawCentered(mag, at: NSPoint(x: 22 + (mag?.size.width ?? 0) / 2, y: barH / 2))

        let listed = !l.results.isEmpty || l.header != nil || l.busy
        if listed {
            NSColor.separatorColor.setFill()
            NSRect(x: 20, y: barH, width: bounds.width - 40, height: 1).fill()
        }
        if let page = l.header {
            drawPage(page, text: text)
        }
        for (i, titled, r) in rowRects() {
            let h = l.results[i]
            if titled {
                draw(h.section.uppercased(), at: NSRect(x: r.minX + 12, y: r.minY - headH + 8, width: r.width - 24, height: 14), size: 10, weight: .semibold, color: .secondaryLabelColor, kern: 0.6)
            }
            let on = i == l.picked
            if on || i == l.hover {
                text.withAlphaComponent(on ? 0.13 : 0.05).setFill()
                NSBezierPath(roundedRect: r, xRadius: 12, yRadius: 12).fill()
            }
            let t = thumbRect(r)
            if numbered {
                draw(h.number > 0 ? "\(h.number)" : "", at: t.offsetBy(dx: 0, dy: 6), size: 12, weight: .medium, color: .tertiaryLabelColor, align: .center, mono: true)
            }
            var right = r.maxX - 12
            if let a = l.adding {
                // adding: ✓ where the song is, and on the picked row what ⏎ does
                let has = a.has?.contains(h.uri) ?? false
                if has { drawCentered(symbol("checkmark", 12, .bold, .controlAccentColor), at: NSPoint(x: right - 7, y: r.midY)) }
                right -= 22
                if on || i == l.hover {
                    draw(has ? "⏎ Remove" : "⏎ Add", at: NSRect(x: right - 70, y: r.midY - 8, width: 70, height: 16), size: 11.5, weight: .medium, color: .tertiaryLabelColor, align: .right)
                    right -= 78
                }
            } else if (on || i == l.hover) && h.opens {
                draw("›", at: NSRect(x: right - 10, y: r.midY - 11, width: 10, height: 20), size: 17, weight: .medium, color: spot == .open(i) ? text : .tertiaryLabelColor)
                right -= 18
            }
            if h.song {
                // a liked song's heart, small and gray like the chevron, in a slot every song row keeps so
                // the lengths line up
                if h.liked { drawCentered(symbol("heart.fill", 10, .semibold, .secondaryLabelColor), at: NSPoint(x: right - 6, y: r.midY)) }
                right -= 20
            }
            if h.ms > 0 {
                draw(mmss(h.ms), at: NSRect(x: right - 44, y: r.midY - 8, width: 44, height: 16), size: 12, weight: .regular, color: .tertiaryLabelColor, align: .right, mono: true)
                right -= 52
            } else if !h.year.isEmpty {
                // an album's year, where a song's length goes: how a discography reads
                draw(h.year, at: NSRect(x: right - 44, y: r.midY - 9, width: 44, height: 18), size: 13, weight: .medium, color: .secondaryLabelColor, align: .right, mono: true)
                right -= 52
            }
            let x = t.maxX + 12
            var nameW = right - x
            if h.explicit { nameW -= 18 }
            let used = draw(h.name, at: NSRect(x: x, y: r.minY + 3, width: nameW, height: 18), size: 13.5, weight: .medium, color: text)
            if h.explicit { drawChip(at: NSPoint(x: x + used + 6, y: r.minY + 6), text: text) }
            draw(h.sub, at: NSRect(x: x, y: r.minY + 20, width: right - x, height: 15), size: 11.5, weight: .regular, color: .secondaryLabelColor)
        }
        // stand-ins for Spotify's results while they're on their way
        if l.busy {
            var y = (rowRects().last.map { $0.2.maxY } ?? listTop + l.topH)
            var k = 0
            while y + hitH <= listTop + room {
                text.withAlphaComponent(0.06).setFill()
                NSBezierPath(roundedRect: NSRect(x: 20, y: y + 5, width: thumb, height: thumb), xRadius: 6, yRadius: 6).fill()
                text.withAlphaComponent(0.07).setFill()
                NSBezierPath(roundedRect: NSRect(x: 60, y: y + 10, width: [180, 140, 210, 160][k % 4], height: 9), xRadius: 4.5, yRadius: 4.5).fill()
                NSBezierPath(roundedRect: NSRect(x: 60, y: y + 24, width: [110, 90, 130, 100][k % 4], height: 7), xRadius: 3.5, yRadius: 3.5).fill()
                y += hitH
                k += 1
            }
        }
        if let n = l.note {
            if let last = rowRects().last {
                // rows and a note (a search that failed past your matching playlist): under them
                draw(n, at: NSRect(x: 24, y: last.2.maxY + 8, width: bounds.width - 48, height: 18), size: 13, weight: .medium, color: .secondaryLabelColor, align: .center)
            } else {
                // the empty list's middle: a symbol, and why
                let top = listTop + l.topH, mid = top + (footRect.minY - top) / 2
                let name = switch n {
                case "no results": "magnifyingglass"
                case "no songs", "no songs match", "no playlist matches": "music.note.list"
                case "starting spot…": "play.circle"
                default: "exclamationmark.triangle"
                }
                drawCentered(symbol(name, 26, .regular, .tertiaryLabelColor), at: NSPoint(x: bounds.midX, y: mid - 26))
                draw(n.prefix(1).uppercased() + n.dropFirst(), at: NSRect(x: 40, y: mid, width: bounds.width - 80, height: 36), size: 13, weight: .medium, color: .secondaryLabelColor, align: .center)
            }
        }
        drawFoot(text: text)
    }

    var pageArtRect: NSRect { NSRect(x: 36, y: listTop + (pageH - pageArt) / 2 - 2, width: pageArt, height: pageArt) }

    /// Atop an album, playlist or artist: back, its cover, its name, and what's in it.
    func drawPage(_ p: Hit, text: NSColor) {
        guard let l = launcher else { return }
        let a = pageArtRect
        draw("‹", at: NSRect(x: 18, y: a.midY - 12, width: 12, height: 22), size: 18, weight: .medium, color: spot == .back ? .labelColor : .tertiaryLabelColor)
        let x = a.maxX + 14, w = bounds.width - x - 20
        let album = p.uri.hasPrefix("spotify:album:")
        var what: [String] = []
        if p.round {
            what.append("Artist")
        } else {
            // an album's artists are its songs'; a playlist's subtitle says it's one
            if album, let by = l.results.first?.sub, !by.isEmpty { what.append(by) } else if !album, !p.sub.isEmpty { what.append(p.sub) }
            if !p.year.isEmpty { what.append(p.year) }
            let songs = l.results.filter { $0.ms > 0 }
            if !songs.isEmpty {
                let mins = (songs.reduce(0) { $0 + $1.ms } + 30000) / 60000
                what.append("\(songs.count) song\(songs.count == 1 ? "" : "s"), " + (mins >= 60 ? "\(mins / 60) hr \(mins % 60) min" : "\(mins) min"))
            }
        }
        draw(p.name, at: NSRect(x: x, y: a.minY + 3, width: w, height: 20), size: 15, weight: .semibold, color: text)
        draw(what.joined(separator: " · "), at: NSRect(x: x, y: a.minY + 24, width: w, height: 15), size: 11.5, weight: .regular, color: .secondaryLabelColor)
    }

    func drawFoot(text: NSColor) {
        guard let l = launcher, let n = l.now else { return }
        let f = footRect
        text.withAlphaComponent(0.035).setFill()
        f.fill()
        NSColor.separatorColor.setFill()
        NSRect(x: 0, y: f.minY, width: f.width, height: 1).fill()
        let right = buttons.last!.0.minX - 8
        draw(n.name, at: NSRect(x: 60, y: f.minY + 9, width: right - 60, height: 17), size: 13, weight: .semibold, color: text)
        draw(n.artists, at: NSRect(x: 60, y: f.minY + 26, width: right - 60, height: 15), size: 11.5, weight: .regular, color: .secondaryLabelColor)
        // shuffle and repeat, when on, sit on a soft pill (the way Music marks them); the
        // symbols themselves are Glyphs (syncButtons)
        for (r, k) in buttons where (k == "shuffle" && n.shuffle) || (k == "repeat" && n.repeatMode != "off") {
            NSColor.quaternaryLabelColor.setFill()
            NSBezierPath(roundedRect: r, xRadius: 8, yRadius: 8).fill()
        }
    }

    /// What isn't vibrant, drawn by `art` over the rest: covers and the picked row's accent.
    func drawArt() {
        guard let l = launcher else { return }
        if let p = l.header {
            drawThumb(l.image(p.cover, size: pageArt), in: pageArtRect, round: p.round, liked: p.uri == "liked")
        }
        for (i, _, r) in rowRects() {
            let h = l.results[i]
            if i == l.picked {
                NSColor.controlAccentColor.setFill()
                NSBezierPath(roundedRect: NSRect(x: r.minX, y: r.minY + 10, width: 3, height: r.height - 20), xRadius: 1.5, yRadius: 1.5).fill()
            }
            if !numbered {
                let t = thumbRect(r)
                drawThumb(l.image(h.cover), in: t, round: h.round, liked: h.uri == "liked")
                // hovered: its cover plays it (an album, playlist or artist whole)
                if i == l.hover && l.adding == nil {
                    let rad = h.round ? t.width / 2 : 6
                    NSColor.black.withAlphaComponent(spot == .cover(i) ? 0.55 : 0.35).setFill()
                    NSBezierPath(roundedRect: t, xRadius: rad, yRadius: rad).fill()
                    drawCentered(symbol("play.fill", 11, .bold, .white), at: NSPoint(x: t.midX + 1, y: t.midY))
                }
            }
        }
        if let t = l.toast { drawToast(t) }
        if let n = l.now {
            let f = footRect
            drawThumb(l.image(n.cover), in: NSRect(x: 20, y: f.midY - thumb / 2, width: thumb, height: thumb), round: false, liked: false)
        }
    }

    /// A toast: a pill centered just above the foot, over whatever row is there, solid so it
    /// reads over it.
    func drawToast(_ t: Toast) {
        let font = NSFont.systemFont(ofSize: 12.5, weight: .medium)
        let words = (t.text as NSString).size(withAttributes: [.font: font]).width
        let w = min(ceil(words) + 52, bounds.width - 60), h: CGFloat = 32
        let r = NSRect(x: (bounds.width - w) / 2, y: footRect.minY - h - 10, width: w, height: h)
        let pill = NSBezierPath(roundedRect: r, xRadius: h / 2, yRadius: h / 2)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.18)
        shadow.shadowBlurRadius = 10
        shadow.shadowOffset = NSSize(width: 0, height: -2)
        shadow.set()
        NSColor.windowBackgroundColor.setFill()
        pill.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSColor.separatorColor.setStroke()
        pill.lineWidth = 0.5
        pill.stroke()
        let tint: NSColor = t.bad ? .systemRed : t.symbol.hasPrefix("heart.fill") ? .systemPink : .controlAccentColor
        let img = symbol(t.symbol, 12, .semibold, tint)
        drawCentered(img, at: NSPoint(x: r.minX + 14 + (img?.size.width ?? 0) / 2, y: r.midY))
        draw(t.text, at: NSRect(x: r.minX + 34, y: r.midY - 8, width: w - 46, height: 17), size: 12.5, weight: .medium, color: .labelColor)
    }

    func drawThumb(_ img: NSImage?, in r: NSRect, round: Bool, liked: Bool) {
        let rad = round ? r.width / 2 : 6
        let path = NSBezierPath(roundedRect: r, xRadius: rad, yRadius: rad)
        NSGraphicsContext.saveGraphicsState()
        path.addClip()
        if let img {
            img.draw(in: r, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        } else if liked {
            NSGradient(starting: NSColor(srgbRed: 0.27, green: 0.16, blue: 0.75, alpha: 1), ending: NSColor(srgbRed: 0.55, green: 0.75, blue: 0.85, alpha: 1))!.draw(in: r, angle: -45)
            drawCentered(symbol("heart.fill", 12, .bold, .white), at: NSPoint(x: r.midX, y: r.midY))
        } else {
            NSColor.quaternaryLabelColor.setFill()
            r.fill()
            drawCentered(symbol("music.note", 13, .regular, .tertiaryLabelColor), at: NSPoint(x: r.midX, y: r.midY))
        }
        NSGraphicsContext.restoreGraphicsState()
    }

    func drawChip(at p: NSPoint, text: NSColor) {
        let r = NSRect(x: p.x, y: p.y, width: 12, height: 12)
        NSColor.tertiaryLabelColor.setFill()
        NSBezierPath(roundedRect: r, xRadius: 2.5, yRadius: 2.5).fill()
        draw("E", at: r.offsetBy(dx: 0, dy: -0.5), size: 8.5, weight: .bold, color: launcher.dark ? .black : .white, align: .center)
    }

    /// One line of text, cut short with "…"; how wide it came out.
    @discardableResult
    func draw(_ s: String, at r: NSRect, size: CGFloat, weight: NSFont.Weight, color: NSColor, align: NSTextAlignment = .left, mono: Bool = false, kern: CGFloat = 0) -> CGFloat {
        guard r.width > 0 else { return 0 }
        let para = NSMutableParagraphStyle()
        para.lineBreakMode = .byTruncatingTail
        para.alignment = align
        let font = mono ? NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight) : NSFont.systemFont(ofSize: size, weight: weight)
        let a = NSAttributedString(string: s, attributes: [.font: font, .foregroundColor: color, .paragraphStyle: para, .kern: kern])
        a.draw(with: r, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        return min(a.size().width, r.width)
    }

    /// An image (a symbol) drawn with its middle at `c`.
    func drawCentered(_ img: NSImage?, at c: NSPoint) {
        guard let img else { return }
        img.draw(in: NSRect(x: c.x - img.size.width / 2, y: c.y - img.size.height / 2, width: img.size.width, height: img.size.height))
    }

    func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ color: NSColor) -> NSImage? {
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: weight).applying(.init(paletteColors: [color]))
        return NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(cfg)
    }
}

/// A menu item that runs a closure.
final class MenuItem: NSMenuItem {
    let run: () -> Void
    init(title: String, run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(go), keyEquivalent: "")
        target = self
    }
    required init(coder: NSCoder) { fatalError() }
    @objc func go() { run() }
}

/// One of the foot's buttons: a vibrant symbol, clicks going through to the card.
final class Glyph: NSImageView {
    var name: String?
    override var allowsVibrancy: Bool { true }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
}

/// Covers and the accent, over the card and outside its vibrancy (blended, they'd wash out).
final class Art: NSView {
    weak var card: Card?
    override var isFlipped: Bool { true }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }  // clicks go to the card
    override func draw(_ dirty: NSRect) { card?.drawArt() }
}

// MARK: the hotkey's spelling

func parseHotKey(_ spec: String) -> (UInt32, UInt32)? {
    var parts = spec.lowercased().split(separator: "+").map(String.init)
    guard let code = parts.popLast().flatMap({ keyCodes[$0] }) else { return nil }
    var mods = 0
    for part in parts {
        switch part {
        case "ctrl": mods |= controlKey
        case "option", "alt": mods |= optionKey
        case "cmd": mods |= cmdKey
        case "shift": mods |= shiftKey
        default: return nil
        }
    }
    return (UInt32(code), UInt32(mods))
}

let keyCodes = [
    "a": kVK_ANSI_A, "b": kVK_ANSI_B, "c": kVK_ANSI_C, "d": kVK_ANSI_D, "e": kVK_ANSI_E, "f": kVK_ANSI_F, "g": kVK_ANSI_G,
    "h": kVK_ANSI_H, "i": kVK_ANSI_I, "j": kVK_ANSI_J, "k": kVK_ANSI_K, "l": kVK_ANSI_L, "m": kVK_ANSI_M, "n": kVK_ANSI_N,
    "o": kVK_ANSI_O, "p": kVK_ANSI_P, "q": kVK_ANSI_Q, "r": kVK_ANSI_R, "s": kVK_ANSI_S, "t": kVK_ANSI_T, "u": kVK_ANSI_U,
    "v": kVK_ANSI_V, "w": kVK_ANSI_W, "x": kVK_ANSI_X, "y": kVK_ANSI_Y, "z": kVK_ANSI_Z,
    "space": kVK_Space, "return": kVK_Return,
]

let app = NSApplication.shared
let launcher = MainActor.assumeIsolated { Launcher() }
app.delegate = launcher
app.setActivationPolicy(.accessory)
app.run()
