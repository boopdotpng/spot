// `--demo`: the launcher to work on, apart from the real one. No hotkey, no login item, nothing
// remembered, and nothing that would change what's playing ever sent: it answers itself, with made
// up music under whatever covers the player has on disk (read only).
//   --demo                   opens at once; esc quits
//   --demo --still           as with Reduce Motion on
//   --demo --live            asks the running player instead, but only what reads (status, search…)
//   --demo --behind          under every other window and never taking keys, for measuring:
//                            --hide-after N hides it (and leaves it running) after N seconds
//   --demo --ghost [ALPHA]   over everything, but see-through and out of the mouse's way: under
//                            other windows nothing of it is composited, and it measures as free
//   --measure                (with any of these) its memory, CPU and whether it's seen, each second
//   --demo --snapshot DIR    goes through the main states by its own keys, light and dark, checks
//                            what each key did, writes PNGs of the window and exits (1: a check failed)

import AppKit
import Carbon.HIToolbox

enum Demo {
    private static let args = CommandLine.arguments
    static let on = args.contains("--demo")
    static let live = on && args.contains("--live")
    static let ghost = on && args.contains("--ghost")
    static var alpha: CGFloat { ghost ? CGFloat(after("--ghost").flatMap(Double.init) ?? 0.02) : 1 }
    static let behind = on && (ghost || args.contains("--behind") || args.contains("--snapshot"))
    static let still = on && args.contains("--still")
    private static func after(_ flag: String) -> String? {
        args.firstIndex(of: flag).flatMap { args.indices.contains($0 + 1) ? args[$0 + 1] : nil }
    }

    // MARK: music that isn't

    private static let lock = NSLock()
    nonisolated(unsafe) private static var playing = true
    nonisolated(unsafe) private static var song = 0
    nonisolated(unsafe) private static var volume = 70
    nonisolated(unsafe) private static var modes = ["shuffle": "on", "repeat": "off"]
    nonisolated(unsafe) private static var liked: Set<String> = ["spotify:track:0", "spotify:track:3", "spotify:track:8"]
    nonisolated(unsafe) private static var has: Set<String> = ["liked", "spotify:playlist:2"]
    nonisolated(unsafe) private static var queued: [Int] = [1, 4]
    nonisolated(unsafe) private(set) static var asked: [String] = []

    /// Name, artist, seconds.
    private static let songs: [(String, String, Int)] = [
        ("Harbour Lights", "Ada Quill", 214), ("Slow Machine", "Tin Atlas", 187), ("Everything We Left on the Kitchen Table", "Marlow & the Weather", 263),
        ("Glasshouse", "Ada Quill", 198), ("Night Bus", "Paper Tigers", 241), ("Overgrown", "Low Orbit, Ada Quill", 305), ("Salt", "Iver", 152),
        ("Second Sun", "Tin Atlas", 229), ("Telephone Wire", "Juno Park", 176), ("Undertow", "Low Orbit", 334), ("Paper Crown", "Juno Park", 201), ("Vesper", "Iver", 268),
    ]
    private static let lists = ["Sunday, slowly", "bops", "for the drive home", "deep work", "Kitchen dancing", "Rain on the skylight", "2009", "gym", "Songs my sister sent me", "Autumn"]

    private static func row(_ i: Int, _ section: String, sub: String? = nil, n: Int = 0) -> String {
        let s = songs[i % songs.count], uri = "spotify:track:\(i)"
        return [uri, s.0, sub ?? s.1, "demo:\(i)", "\(s.2 * 1000)", i == 4 ? "1" : "", section, n > 0 ? "\(n)" : "", "", liked.contains(uri) ? "1" : ""].joined(separator: "\t")
    }
    private static func album(_ i: Int, _ section: String, _ sub: String, year: String = "") -> String {
        ["spotify:album:\(i)", ["Harbour Lights", "Slow Machine", "Afterglow", "Small Hours", "The Long Field"][i % 5], sub, "demo:\(i)", "0", "", section, "", year, ""].joined(separator: "\t")
    }

    static func answer(_ a: [String]) -> (Int, String) {
        let reads = ["status", "lists", "search", "songs", "song", "radio", "has"]
        if live {
            // read only, whatever is pressed
            if a.first == "launcher", a.count > 1, reads.contains(a[1]) { return talk(a) }
            return (0, "")
        }
        lock.lock()
        defer { lock.unlock() }
        asked.append(a.joined(separator: " "))
        guard a.first == "launcher", a.count > 1 else {
            switch (a.first, a.last ?? "") {
            case ("set", let s) where s.hasPrefix("paused="): playing = s == "paused=no"
            case ("set", let s) where s.hasPrefix("volume="):
                let v = String(s.dropFirst("volume=".count))
                if let d = Int(v) { volume = max(0, min(100, (v.hasPrefix("+") || v.hasPrefix("-") ? volume + d : d))) }
            case ("set", let s): modes[String(s.prefix { $0 != "=" })] = String(s.drop { $0 != "=" }.dropFirst())
            case ("next", _): song = (song + 1) % songs.count
            case ("prev", _): song = (song + songs.count - 1) % songs.count
            case ("add", _) where a.count == 3: if a[1] == "liked" { liked.insert(a[2]) } else { has.insert(a[1]) }
            case ("remove", _) where a.count == 3: if a[1] == "liked" { liked.remove(a[2]) } else { has.remove(a[1]) }
            default: break
            }
            return (0, "")
        }
        switch a[1] {
        case "status":
            let s = songs[song], uri = "spotify:track:\(song)"
            return (0, [playing ? "1" : "", s.0, s.1, uri, "demo:\(song)", "\(s.2 * 380)", "\(s.2 * 1000)", modes["shuffle"] == "on" ? "1" : "", modes["repeat"] ?? "off", liked.contains(uri) ? "1" : "", "\(volume)", "1"].joined(separator: "\t"))
        case "lists":
            var out: [String] = []
            for i in 0..<15 where i != song {  // as the player does, less what is playing
                switch i % 4 {
                case 1: out.append(album(i, "Recent", "Album · \(songs[i % songs.count].1)"))
                case 0 where i == 8: out.append(["spotify:artist:7", "Ada Quill", "Artist", "demo:artist", "0", "", "Recent", "", "", ""].joined(separator: "\t"))
                default: out.append(row(i, "Recent").replacingOccurrences(of: "\t\(songs[i % songs.count].2 * 1000)\t", with: "\t0\t"))
                }
            }
            out.append("liked\tLiked Songs\tPlaylist\t\t0\t\tYour playlists\t\t\t\t1")
            for (i, n) in lists.enumerated() { out.append("spotify:playlist:\(i)\t\(n)\tPlaylist\t\(i == 6 ? "" : "demo:\(20 + i)")\t0\t\tYour playlists\t\t\t\t1") }
            return (0, out.joined(separator: "\n"))
        case "search" where a.last?.hasPrefix("zz") ?? false: return (0, "")
        case "search":
            usleep(120_000)
            return (0, [album(0, "Top result", "Album · Ada Quill", year: "2021"), row(0, "Songs", sub: "Ada Quill · Harbour Lights"), row(4, "Songs", sub: "Paper Tigers · Night Bus"), row(3, "Songs", sub: "Ada Quill · Harbour Lights"),
                        album(8, "Albums", "Juno Park", year: "2018"), ["spotify:artist:7", "Ada Quill", "Artist", "demo:artist", "0", "", "Artists", "", "", ""].joined(separator: "\t")].joined(separator: "\n"))
        case "songs" where a[2].hasPrefix("spotify:artist:"):
            return (0, ([0, 3, 5].map { row($0, "Popular", sub: "Harbour Lights") } + [(0, "2021"), (12, "2018"), (13, "2015")].map { album($0.0, "Albums", "Album · 11 songs", year: $0.1) } + [(9, "2022")].map { album($0.0, "Singles", "Single · 1 song", year: $0.1) }).joined(separator: "\n"))
        case "songs":
            let one = a[2].hasPrefix("spotify:album:")
            return (0, (0..<songs.count).map { row($0, "", sub: one ? "Ada Quill" : nil, n: one ? $0 + 1 : 0) }.joined(separator: "\n"))
        case "song":
            return (0, [album(0, "Album", "Album"), ["spotify:artist:7", "Ada Quill", "Artist", "demo:artist", "0", "", "Artists"].joined(separator: "\t"), "spotify:playlist:r\tHarbour Lights Radio\tRadio\tdemo:0\t0\t\tRadio"].joined(separator: "\n"))
        case "radio": return (0, "spotify:playlist:r\tHarbour Lights Radio\tRadio\tdemo:0\t0\t\tRadio")
        case "has": return (0, has.joined(separator: "\n"))
        case "upnext":
            let q = queued.enumerated().map { row($0.element, "Queued", n: $0.offset + 1) }
            let rest = [2, 3, 5, 6].enumerated().map { row($0.element, "Next from bops", n: queued.count + $0.offset + 1) }
            return (0, (q + rest).joined(separator: "\n"))
        case "jump":
            if let n = a.last.flatMap(Int.init) { song = n % songs.count; playing = true }
            return (0, "")
        case "dequeue":
            if let n = a.last.flatMap(Int.init), queued.indices.contains(n) {
                let s = songs[queued.remove(at: n) % songs.count].0
                return (0, s)
            }
            return (1, "only queued songs can be removed")
        case "move":
            if a.count >= 4, let from = Int(a[2]), let to = Int(a[3]), queued.indices.contains(from), queued.indices.contains(to) {
                let item = queued.remove(at: from)
                queued.insert(item, at: to)
                return (0, "")
            }
            return (1, "only queued songs can be reordered")
        case "resolve":
            return (0, row(0, "From link", sub: "Song · Ada Quill"))
        case "playnext":
            return (0, "")
        case "play", "from":
            if let n = a.last?.split(separator: ":").last.flatMap({ Int($0) }) { (song, playing) = (n % songs.count, true) }
            return (0, "")
        default: return (0, "")
        }
    }

    /// Something like a song at 112 beats a minute.
    static func levels() -> [Int] {
        lock.lock()
        let on = playing
        lock.unlock()
        guard on else { return [Int](repeating: 0, count: 17) }
        let t = Date().timeIntervalSinceReferenceDate
        let beat = pow(1 - (t * 112 / 60).truncatingRemainder(dividingBy: 1), 3)
        let bands = (0..<16).map { i -> Int in
            let f = Double(i), tilt = 1 - f / 24
            let v = (0.42 + 0.3 * sin(t * (1.7 + f * 0.31) + f * 1.9) + 0.22 * sin(t * (5.1 + f * 0.7) + f)) * tilt + (i < 4 ? beat * 0.5 : 0)
            return max(0, min(99, Int(v * 99)))
        }
        return bands + [Int(beat * 99)]
    }

    /// The covers on disk stand in, whichever they are; with none, plain squares of color.
    private static let files: ([String], [String]) = {
        let dir = NSHomeDirectory() + "/.cache/spot/art"
        let all = ((try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? []).sorted()
        func of(_ mark: String) -> [String] { all.filter { $0.contains(mark) && $0.hasPrefix("i.scdn.co") }.map { dir + "/" + $0 } }
        return (of("_ab67616d00001e02"), of("_ab67616100005174"))
    }()

    static func cover(_ url: String) -> Data? {
        guard url.hasPrefix("demo:") else { return nil }
        let seed = after("--covers").flatMap { Int($0) } ?? 40
        if url == "demo:artist" { return files.1.isEmpty ? nil : try? Data(contentsOf: URL(fileURLWithPath: files.1[seed % files.1.count])) }
        let n = Int(url.dropFirst(5)) ?? 0
        if !files.0.isEmpty { return try? Data(contentsOf: URL(fileURLWithPath: files.0[(seed + n * 67) % files.0.count])) }
        let c = bitmap(64, 64)
        c.setFillColor(NSColor(hue: CGFloat(n % 9) / 9, saturation: 0.7, brightness: 0.8, alpha: 1).cgColor)
        c.fill(CGRect(x: 0, y: 0, width: 64, height: 64))
        return c.makeImage().flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }
    }

    // MARK: running it

    @MainActor
    static func start(_ l: Launcher) {
        l.panel.ignoresMouseEvents = ghost
        if behind && !ghost { l.panel.level = NSWindow.Level(Int(CGWindowLevelForKey(.desktopIconWindow)) + 1) }
        if args.contains("--light") { l.panel.appearance = NSAppearance(named: .aqua) }
        if args.contains("--dark") { l.panel.appearance = NSAppearance(named: .darkAqua) }
        l.show()
        if let n = after("--hide-after").flatMap(Double.init) { DispatchQueue.main.asyncAfter(deadline: .now() + n) { l.hide() } }
        if args.contains("--measure") {
            var spent = cpu()
            Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
                MainActor.assumeIsolated {
                    let now = cpu()
                    print(String(format: "%4.0f MB  %4.1f%%  ", footprint(), (now - spent) * 100), l.closed ? "hidden" : l.panel.occlusionState.contains(.visible) ? "seen" : "covered")
                    fflush(stdout)
                    spent = now
                }
            }
        }
        if let dir = after("--snapshot") { Task { @MainActor in await snapshots(l, dir) } }
    }

    /// Seconds of processor time so far.
    private static func cpu() -> Double {
        var u = rusage()
        getrusage(RUSAGE_SELF, &u)
        return Double(u.ru_utime.tv_sec + u.ru_stime.tv_sec) + Double(u.ru_utime.tv_usec + u.ru_stime.tv_usec) / 1e6
    }

    /// What Activity Monitor calls its memory, the window server's buffers for it included, in MB.
    private static func footprint() -> Double {
        var i = task_vm_info_data_t()
        var n = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        withUnsafeMutablePointer(to: &i) { p in
            p.withMemoryRebound(to: integer_t.self, capacity: Int(n)) { _ = task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &n) }
        }
        return Double(i.phys_footprint) / 1_048_576
    }

    @MainActor
    private static func snapshots(_ l: Launcher, _ dir: String) async {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        var failed = 0
        func wait(_ s: Double) async { try? await Task.sleep(nanoseconds: UInt64(s * 1e9)) }
        func check(_ ok: Bool, _ what: String) {
            print(ok ? "ok   \(what)" : "FAIL \(what)")
            if !ok { failed += 1 }
        }
        /// What was last sent to the player, once the queue it's sent from has caught up.
        func sent(_ s: String, _ what: String) async {
            await wait(0.12)
            lock.withLock { check(asked.contains(s), "\(what): \(s)") }
        }
        func press(_ code: Int, _ mods: NSEvent.ModifierFlags = [], _ ch: String = "") {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: l.panel.windowNumber, context: nil, characters: ch, charactersIgnoringModifiers: ch, isARepeat: false, keyCode: UInt16(code))!
            _ = l.key(e)
        }
        func type(_ s: String) {
            l.field.stringValue = s
            l.field.currentEditor()?.selectedRange = NSRange(location: (s as NSString).length, length: 0)
            l.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
        }
        /// A click on the card at x, y from its top left.
        func click(_ x: CGFloat, _ y: CGFloat) {
            let at = NSPoint(x: margin + x, y: height - margin - y)
            for t in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let e = NSEvent.mouseEvent(with: t, location: at, modifierFlags: [], timestamp: 0, windowNumber: l.panel.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
                if t == .leftMouseDown { l.card.mouseDown(with: e) } else { l.card.mouseUp(with: e) }
            }
        }
        /// A trackpad or wheel scroll on the card at x, y from its top left.
        func scroll(_ x: CGFloat, _ y: CGFloat, dx: Int32, dy: Int32, trackpad: Bool, phase: NSEvent.Phase = []) {
            let at = NSPoint(x: margin + x, y: height - margin - y)
            let cg = CGEvent(scrollWheelEvent2Source: nil, units: trackpad ? .pixel : .line, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)!
            if let screenH = NSScreen.screens.first?.frame.height {
                cg.location = CGPoint(x: at.x, y: screenH - at.y)
            }
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: trackpad ? 1 : 0)
            cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
            if trackpad {
                cg.setIntegerValueField(.scrollWheelEventPointDeltaAxis1, value: Int64(dy))
                cg.setIntegerValueField(.scrollWheelEventPointDeltaAxis2, value: Int64(dx))
            }
            if let e = NSEvent(cgEvent: cg) { l.card.scrollWheel(with: e) }
        }
        var tone = ""
        func shoot(_ name: String) {
            guard let img = grab(CGWindowID(l.panel.windowNumber)), let d = NSBitmapImageRep(cgImage: img).representation(using: .png, properties: [:]) else {
                return check(false, "picture of \(name)")
            }
            try? d.write(to: URL(fileURLWithPath: "\(dir)/\(name)-\(tone).png"))
        }
        for look in [NSAppearance.Name.darkAqua, .aqua] {
            tone = look == .darkAqua ? "dark" : "light"
            l.panel.appearance = NSAppearance(named: look)
            l.show()
            for _ in 0..<50 where l.results.isEmpty { await wait(0.1) }  // a new build's first launch is slow
            await wait(1.6)
            shoot("home")
            let shelfY = l.card.shelf.coverTop(0) + 30
            scroll(width / 2, shelfY, dx: -60, dy: 90, trackpad: true, phase: .began)
            check(abs(l.card.shelf.offset - 60) < 0.5 && !l.card.shelf.hasScrollAnimation, "trackpad horizontal scroll ignores opposite vertical drift and tracks 1:1 (\(l.card.shelf.offset))")
            scroll(width / 2, shelfY, dx: -120, dy: -40, trackpad: true, phase: .changed)
            check(abs(l.card.shelf.offset - 180) < 0.5, "trackpad horizontal scroll continues cleanly (\(l.card.shelf.offset))")
            await wait(0.3)
            shoot("shelves-scrolled")
            scroll(width / 2, shelfY, dx: 0, dy: -2, trackpad: false)
            check(abs(l.card.shelf.offset - 228) < 0.5, "discrete vertical wheel scrolls shelf (\(l.card.shelf.offset))")
            scroll(width / 2, shelfY, dx: 500, dy: 0, trackpad: true, phase: .began)
            check(l.card.shelf.offset == 0, "trackpad scroll clamps at left edge (\(l.card.shelf.offset))")
            press(kVK_RightArrow); press(kVK_RightArrow); press(kVK_RightArrow)
            check(l.picked == 3, "→ → → is along the shelf (\(l.picked) of \(l.results.count))")
            await wait(0.5)
            shoot("shelves")
            press(kVK_DownArrow)
            check(l.results[l.picked].section == "Your playlists", "↓ is the other shelf")
            press(kVK_RightArrow)
            await wait(0.5)
            shoot("shelves-playlists")
            press(kVK_ANSI_KeypadEnter, .option)
            check(l.inside != nil, "⌥⏎ opens a playlist")
            await wait(0.6)
            shoot("playlist")
            press(kVK_LeftArrow)
            check(l.home && l.results[l.picked].section == "Your playlists", "← goes back to where it was on the shelf")
            press(kVK_Tab)
            check(l.picked == 0, "tab is the next shelf")
            press(kVK_PageDown)
            check(l.picked == 5, "page down is 5 covers on")
            press(kVK_DownArrow, .command)
            check(l.picked == l.results.count - 1, "⌘↓ is the last")
            press(kVK_UpArrow, .command)
            press(kVK_Space, [], " ")
            await sent("set paused=yes", "space pauses")
            await wait(0.8)
            shoot("paused")
            press(kVK_Space, [], " ")

            press(kVK_ANSI_Slash, .command, "/")
            check(l.showHelp, "⌘/ opens shortcuts")
            await wait(0.3)
            shoot("help")
            press(kVK_Escape)
            check(!l.showHelp, "esc closes shortcuts")

            press(kVK_ANSI_U, .command, "u")
            await wait(0.4)
            check(l.inside?.parent.isQueue ?? false, "⌘U opens Up Next")
            shoot("upnext")
            press(kVK_DownArrow, .option)
            await sent("launcher move 0 1", "⌥↓ reorders queued track")
            await wait(0.3)
            press(kVK_ANSI_LeftBracket, .command, "[")
            check(l.home, "⌘[ goes back")

            type("@ada")
            await wait(0.5)
            check(l.results.count > 0 && !l.busy, "@ filter searches")
            shoot("filter")
            press(kVK_Return, .shift)
            await sent("launcher playnext spotify:album:0", "⇧⏎ plays next")
            press(kVK_ANSI_2, .command, "2")
            await sent("launcher play spotify:track:0", "⌘2 plays 2nd result immediately")
            await wait(0.3)
            l.show()
            for _ in 0..<50 where l.results.isEmpty { await wait(0.05) }

            type("harbour")
            await wait(0.05)
            shoot("typing-waiting")
            await wait(0.8)
            check(l.results.count == 6 && !l.busy, "search has its results")
            shoot("typing")
            press(kVK_DownArrow); press(kVK_DownArrow)
            check(l.picked == 2, "↓ moves in the list")
            await wait(0.5)
            shoot("typing-song")
            press(kVK_RightArrow)
            await wait(0.4)
            check(l.inside?.parent.isTrack ?? false, "→ opens a song's page")
            shoot("song")
            press(kVK_RightArrow)
            await wait(0.6)
            check(l.pages.count == 2 && l.results.count == 12, "→ again opens its album")
            shoot("album")
            type("glass")
            check(l.results.count == 1, "typing finds in the album")
            press(kVK_Escape)
            check(l.query.isEmpty && l.pages.count == 2, "esc empties the bar first")
            press(kVK_Escape); press(kVK_Delete)
            check(l.query == "harbour" && l.pages.isEmpty, "esc and ⌫ go back, words and all")
            press(kVK_DownArrow, .command)
            press(kVK_RightArrow)
            await wait(0.6)
            shoot("artist")
            press(kVK_Delete, .command)
            check(l.home, "⌘⌫ goes home")
            press(kVK_ANSI_O, .command, "o")
            await wait(0.5)
            check(l.inside?.parent.uri == "spotify:track:0" && l.results.first?.kind == "Album", "⌘O opens what's playing")
            shoot("now-open")
            press(kVK_ANSI_O, .command, "o")
            check(l.pages.count == 1, "⌘O there again stays")
            press(kVK_LeftArrow)
            check(l.home, "← goes back home from it")
            press(kVK_ANSI_O, .control, "o")
            await wait(0.4)
            check(l.inside?.parent.uri == "spotify:track:0" && l.field.stringValue.isEmpty, "⌃O opens now playing without inserting a newline")
            press(kVK_LeftArrow)
            check(l.home, "← goes back home from ⌃O")
            func bar(_ x: CGFloat) -> NSView? {
                l.card.hitTest(l.card.convert(NSPoint(x: x, y: barH / 2), to: l.card.superview))
            }
            check([20, 50, 200, width - 30].allSatisfy { bar($0) === l.card }, "the empty search bar drags the window all along")
            l.field.stringValue = "abc"
            check(bar(50)?.isDescendant(of: l.field) ?? false, "the mouse edits what's typed")
            check(bar(200) === l.card, "past what's typed, the bar drags the window")
            l.field.stringValue = ""
            l.card.trackMouse(NSPoint(x: heroX + 20, y: heroRect.minY + 14))
            await wait(0.2)
            shoot("now-hover")
            click(heroX + 20, heroRect.minY + 14)
            check(l.inside?.parent.uri == "spotify:track:0", "a click on the playing song's name opens it")
            press(kVK_Delete, .command)
            click(heroRect.midX, heroRect.midY)
            check(l.inside?.parent.uri == "spotify:track:0", "a click on its cover does too")
            press(kVK_Delete, .command)
            type("harbour")
            await wait(0.8)
            click(100, footTop + 20)
            check(l.inside?.parent.uri == "spotify:track:0", "and one on it at the foot")
            press(kVK_LeftArrow)
            check(l.query == "harbour", "← goes back to the search")
            type("")
            press(kVK_ANSI_P, .command, "p")
            check(l.adding != nil, "⌘P adds")
            await wait(0.5)
            press(kVK_DownArrow)
            press(kVK_Space, [], " ")
            await sent("add spotify:playlist:0 spotify:track:0", "space toggles playlist in ⌘P")
            await wait(0.3)
            shoot("adding")
            press(kVK_Return)
            await sent("remove spotify:playlist:0 spotify:track:0", "⏎ again takes it out")
            press(kVK_Escape)
            check(l.home, "esc is done adding")
            press(kVK_ANSI_L, .command, "l")
            await sent("remove liked spotify:track:0", "⌘L unlikes what's playing")
            await wait(0.3)
            shoot("toast")
            press(kVK_ANSI_L, .command, "l")
            await sent("add liked spotify:track:0", "⌘L likes it again")
            press(kVK_ANSI_Equal, .command, "=")
            await sent("set volume=+5", "⌘+ raises volume")
            press(kVK_ANSI_R, .command, "r")
            await wait(0.5)
            check(l.inside?.parent.kind == "Radio", "⌘R opens its radio")
            press(kVK_Delete, .command)
            press(kVK_ANSI_S, [.command, .option], "s")
            await sent("set shuffle=off", "⌥⌘S")
            press(kVK_ANSI_S, [.command, .option], "s")
            press(kVK_ANSI_R, [.command, .option], "r")
            await sent("set repeat=all", "⌥⌘R")
            press(kVK_ANSI_R, [.command, .option], "r"); press(kVK_ANSI_R, [.command, .option], "r")
            press(kVK_RightArrow, .command)
            await sent("next", "⌘→")
            await wait(0.6)
            shoot("next")
            press(kVK_RightArrow, .command)
            await wait(0.6)
            shoot("long-title")
            press(kVK_LeftArrow, .command)
            press(kVK_LeftArrow, .command)
            await sent("prev", "⌘←")
            press(kVK_RightArrow, [.command, .option])
            await sent("set seek=+10", "⌥⌘→")
            let bar = l.card.progress.rect
            click(bar.midX, bar.midY)
            await sent("set seek=107", "a click half way along the song")
            let firstShelfY = l.card.shelf.coverTop(0) + 30
            l.card.trackMouse(NSPoint(x: Shelf.lead + 20, y: firstShelfY))
            await wait(0.3)
            shoot("hover")
            click(Shelf.lead + 20, firstShelfY)
            await wait(0.5)
            check(l.inside != nil, "a click on an album cover opens it")
            click(30, 28)
            check(l.home, "a click on ‹ goes back")
            l.show()
            type("zzz")
            await wait(0.6)
            shoot("nothing")
            type("")
            press(kVK_Return, .command)
            await sent("launcher queue spotify:album:1", "⌘⏎ queues the picked cover")
            await wait(0.3)
            l.show()
            press(kVK_DownArrow); press(kVK_Return)
            await sent("launcher play liked", "⏎ plays the picked cover")
            await wait(0.4)
            check(!l.panel.isVisible && l.closed, "⏎ hides the bar")
            lock.withLock { (asked, song, queued) = ([], 0, [1, 4]) }
        }
        exit(failed == 0 ? 0 : 1)
    }

    /// A window's own picture, glass and all. The call left the SDK for ScreenCaptureKit, which
    /// asks for the whole screen; a process may still take its own windows' with this one.
    private static func grab(_ id: CGWindowID) -> CGImage? {
        typealias Grab = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        guard let f = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage") else { return nil }
        // just that window, its bounds, at full resolution
        return unsafeBitCast(f, to: Grab.self)(.null, 1 << 3, id, 1 << 3 | 1 << 0)?.takeRetainedValue()
    }
}
