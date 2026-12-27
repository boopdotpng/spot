// Spot Launcher: ⌥Space from any app opens a Liquid Glass bar that finds music on Spotify through
// the running spot and plays what you pick. The playing song's (or highlighted result's) cover art
// lights the glass and accents the interface.
//
// Home (nothing typed): compact Now Playing over a single clean cover shelf (Recent / Playlists).
//   ← → ↑ ↓     move across shelves (Tab: other shelf, Page Up/Down: jump 5)
//   ⏎           play immediately, ⌘⏎ add to queue, ⌥⏎ (or ⌥→) open
//   Space       play or pause
// Typed in: up to 3 matching local playlists, then Spotify's top result, songs, albums, artists
// and playlists in a full-width list.
//   ↑ ↓         move (Tab: next section, Page Up/Down: page)
//   ⏎           play immediately, ⌘⏎ add to queue
//   → / ⌥⏎      open album, playlist, artist, or song details
//   ← / ⌘[ / Esc go back (Esc clears filter first inside a list; ⌘⌫ goes straight Home)
// Anywhere:
//   ⌘L like, ⌘P add to playlists, ⌘R song radio, ⌘C copy link, ⌘O now playing details,
//   ⌘U Up Next queue, ⌘− / ⌘+ volume, ⌥⌘S shuffle, ⌥⌘R repeat, ⌘← ⌘→ prev/next,
//   ⌥⌘← ⌥⌘→ seek ±10s, ⌘/ keyboard shortcuts, Esc or ⌘W hide, ⌘Q quit.

import AppKit
import Carbon.HIToolbox
import ServiceManagement

// MARK: the window

final class Panel: NSPanel {
    override var canBecomeKey: Bool { !Demo.behind }
}

final class Field: NSTextField {
    override var acceptsFirstResponder: Bool { true }
}

@MainActor
final class Launcher: NSObject, NSApplicationDelegate, NSWindowDelegate, NSTextFieldDelegate {
    var panel: Panel!
    var card: Card!
    var field: Field!
    var statusBar: StatusBar!
    var hotKey: EventHotKeyRef?
    var fades = 0
    var hiding = false

    // what's listed
    var results: [Hit] = []
    var picked = 0
    var scroll = 0
    var recent: [Hit] = []
    var playlists: [Hit] = []
    var pages: [Page] = []
    var inside: Page? { pages.last }
    var adding: Adding?
    var listed: [Hit] = []
    var header: Hit? { adding?.song ?? inside?.parent }
    var note: String?
    var toast: Toast?
    var toastGen = 0
    var busy = false
    var generation = 0
    var now: Now?
    var moved = true
    var closed = true
    /// True once the user navigates onto a Home shelf tile; determines whether ⌘L/⌘P/⌘R/⌘C
    /// target the picked tile vs. what's currently playing.
    var browsingHome = false
    /// `⌘/`: keyboard shortcut sheet.
    var showHelp = false
    /// `⏎` / `⇧⏎` / `⌘⏎` pressed while a search is still in-flight.
    enum ChooseMode { case play, playNext, queue }
    var pendingChoose: (gen: Int, mode: ChooseMode)?
    /// Resolved Spotify link currently sitting on the clipboard (if not copied by us).
    var clipboardHit: Hit?
    var clipboardRaw: String?
    var lastCopiedLink: String?

    let covers = Covers()
    let levels = Levels()
    private var clock: Timer?
    private let shadow = CALayer()

    var query: String { field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    var onHome: Bool { query.isEmpty && inside == nil }
    var home: Bool { onHome && adding == nil }
    /// Recent items excluding the currently playing song (and its album, which shares the same
    /// cover and is already one `⌘O` or click away in the hero).
    var visibleRecent: [Hit] {
        guard let n = now else { return recent }
        return recent.filter { h in
            if h.uri == n.uri { return false }
            if !n.cover.isEmpty && !h.cover.isEmpty && h.cover == n.cover { return false }
            return true
        }
    }
    var shelves: [Range<Int>] {
        let split = results.firstIndex { $0.section != "Recent" } ?? results.count
        return [0..<split, split..<results.count].filter { !$0.isEmpty }
    }
    var snapshot: Snapshot { Snapshot(back: results, picked: picked, scroll: scroll, query: field.stringValue, listed: listed) }

    func applicationDidFinishLaunching(_ n: Notification) {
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
        panel.hasShadow = false
        panel.hidesOnDeactivate = false
        panel.delegate = self
        panel.animationBehavior = .none

        let root = NSView(frame: NSRect(x: 0, y: 0, width: width + 2 * margin, height: height))
        root.wantsLayer = true
        let frame = root.bounds.insetBy(dx: margin, dy: margin)
        let under = NSView(frame: frame)
        under.wantsLayer = true
        shadow.frame = under.bounds
        shadow.shadowPath = CGPath(roundedRect: under.bounds, cornerWidth: corner, cornerHeight: corner, transform: nil)
        shadow.shadowOpacity = 0.5
        shadow.shadowRadius = 17
        shadow.shadowOffset = CGSize(width: 0, height: -7)
        under.layer?.addSublayer(shadow)
        root.addSubview(under)

        card = Card(frame: NSRect(origin: .zero, size: frame.size))
        card.wantsLayer = true
        card.launcher = self
        covers.arrived = { [weak self] in self?.card.refresh() }
        field = Field(frame: NSRect(x: 48, y: (barH - 22) / 2 + 1, width: frame.width - 48 - 20, height: 22))
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = .systemFont(ofSize: 16.5, weight: .regular)
        field.cell?.isScrollable = true
        field.cell?.wraps = false
        field.delegate = self
        card.addSubview(field)

        let glass: NSView
        if #available(macOS 26, *) {
            let g = NSGlassEffectView(frame: frame)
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
        statusBar = StatusBar(launcher: self)
        applyColors()

        let center = NSWorkspace.shared.notificationCenter
        center.addObserver(self, selector: #selector(appearanceChanged), name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
            guard let self, self.panel.isKeyWindow, !Demo.behind else { return e }
            if self.hiding { return nil }
            return self.key(e) ? nil : e
        }
        if !Demo.on { registerHotKey() }
        center.addObserver(self, selector: #selector(spaceChanged), name: NSWorkspace.activeSpaceDidChangeNotification, object: nil)
        DistributedNotificationCenter.default().addObserver(self, selector: #selector(appearanceChanged), name: Notification.Name("AppleInterfaceThemeChangedNotification"), object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(appearanceChanged), name: NSColor.systemColorsDidChangeNotification, object: nil)
        if !Demo.on || Demo.live {
            Thread.detachNewThread {
                watchPlayer {
                    onMain {
                        guard let me = NSApp.delegate as? Launcher else { return }
                        me.fetchNow()
                    }
                }
            }
        }
        if Demo.on { return Demo.start(self) }
        let login = SMAppService.mainApp
        if Bundle.main.bundlePath.contains("/Applications/"), login.status == .notRegistered || login.status == .notFound {
            do { try login.register() } catch { NSLog("spot launcher: couldn't add the login item (status \(login.status.rawValue)): \(error)") }
        }
        if CommandLine.arguments.contains("--show") { show() }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        show()
        return false
    }

    var dark: Bool { panel.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua }

    func setPlaceholder() {
        let hint: String
        if adding != nil {
            hint = "add to a playlist…"
        } else if inside?.parent.isQueue ?? false {
            hint = "filter up next…"
        } else if let p = inside?.parent {
            hint = "find in \(p.name)"
        } else {
            hint = "search songs, albums, artists, playlists"
        }
        field.placeholderAttributedString = NSAttributedString(string: hint,
            attributes: [.foregroundColor: NSColor.secondaryLabelColor, .font: NSFont.systemFont(ofSize: 16.5)])
    }

    func applyColors() {
        field.textColor = .labelColor
        setPlaceholder()
        (field.currentEditor() as? NSTextView)?.insertionPointColor = .labelColor
        card.refresh(animated: false)
    }

    func tintShadow(_ c: NSColor?) {
        let to = (c ?? .black).blended(withFraction: 0.72, of: .black) ?? .black
        ease(shadow, "shadowColor", to.cgColor, closed ? 0 : 0.6)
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
        let wanted = UserDefaults.standard.string(forKey: "hotkey") ?? "option+space"
        guard let (code, mods) = parseHotKey(wanted) ?? parseHotKey("option+space") else { return }
        let id = EventHotKeyID(signature: OSType(0x5350_4F54), id: 1)
        let status = RegisterEventHotKey(code, mods, id, GetApplicationEventTarget(), 0, &hotKey)
        if status != noErr { NSLog("spot launcher: couldn't register \(wanted) (\(status)); is something else using it?") }
    }

    // MARK: open and close

    func show() {
        fades += 1
        (hiding, closed) = (false, true)
        covers.retry()
        reset()
        if !panel.isVisible {
            let (midX, bottom) = resting()
            panel.setFrameOrigin(NSPoint(x: midX - panel.frame.width / 2, y: bottom - margin))
            panel.alphaValue = 0
        }
        if Demo.behind { panel.orderFront(nil) } else { panel.makeKeyAndOrderFront(nil) }
        panel.makeFirstResponder(field)
        applyColors()
        closed = false
        card.refresh()
        levels.open { [weak self] l in
            guard let self, !self.showHelp, !self.closed, !still else { return }
            self.card.hear(l)
        }
        clock?.invalidate()
        clock = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.home, self.now?.playing ?? false else { return }
                self.card.tick()
            }
        }
        clock?.tolerance = 0.1
        fetchNow()
        checkClipboard()
        ask(["launcher", "lists"]) { code, text in
            if code == 3 {
                self.note = "starting spot…"
                self.card.refresh()
                DispatchQueue.global().async {
                    startSpot()
                    onMain { self.note = nil; self.fetchLists(); self.fetchNow() }
                }
                return
            }
            self.gotLists(code, text)
        }
        NSAnimationContext.runAnimationGroup { c in
            c.duration = 0.12
            panel.animator().alphaValue = Demo.alpha
        }
        guard !still else { return }
        let pop = CASpringAnimation(keyPath: "transform")
        (pop.mass, pop.stiffness, pop.damping) = (1, 420, 26)
        pop.fromValue = NSValue(caTransform3D: shrunk())
        pop.toValue = NSValue(caTransform3D: CATransform3DIdentity)
        pop.duration = pop.settlingDuration
        panel.contentView?.layer?.add(pop, forKey: "scale")
    }

    func hide() {
        guard panel.isVisible, !hiding else { return }
        fades += 1
        let g = fades
        hiding = true
        levels.close()
        clock?.invalidate()
        let out = CABasicAnimation(keyPath: "transform")
        out.toValue = NSValue(caTransform3D: shrunk())
        out.duration = 0.1
        out.timingFunction = CAMediaTimingFunction(name: .easeIn)
        (out.fillMode, out.isRemovedOnCompletion) = (.forwards, false)
        if !still { panel.contentView?.layer?.add(out, forKey: "scale") }
        NSAnimationContext.runAnimationGroup({ c in
            c.duration = 0.1
            panel.animator().alphaValue = 0
        }, completionHandler: {
            MainActor.assumeIsolated {
                guard let me = NSApp.delegate as? Launcher, me.fades == g else { return }
                me.hiding = false
                me.panel.orderOut(nil)
                me.panel.contentView?.layer?.removeAnimation(forKey: "scale")
                me.closed = true
                me.card.halt()
                me.reset()
                if Demo.on && !Demo.behind { NSApp.terminate(nil) }
            }
        })
    }

    func shrunk() -> CATransform3D {
        guard let l = panel.contentView?.layer else { return CATransform3DIdentity }
        let (x, y) = (l.bounds.width * (0.5 - l.anchorPoint.x), l.bounds.height * (0.5 - l.anchorPoint.y))
        return CATransform3DTranslate(CATransform3DScale(CATransform3DMakeTranslation(x, y, 0), 0.97, 0.97, 1), -x, -y, 0)
    }

    func reset() {
        generation += 1
        pendingChoose = nil
        field.stringValue = ""
        results = visibleRecent + playlists
        pages = []
        listed = []
        note = nil
        busy = false
        picked = 0
        scroll = 0
        browsingHome = false
        showHelp = false
        if toast != nil {
            toast = nil
            card.showToast(nil)
        }
        moved = true
        adding = nil
        setPlaceholder()
        card.spot = .none
        card.scrub = nil
        card.shelf.rewind()
        card.refresh()
    }

    func resting() -> (CGFloat, CGFloat) {
        let d = UserDefaults.standard
        if !Demo.on, d.object(forKey: "midX") != nil {
            let (x, y) = (d.double(forKey: "midX"), d.double(forKey: "bottom"))
            if NSScreen.screens.contains(where: { NSMouseInRect(NSPoint(x: x, y: y + 20), $0.visibleFrame, false) }) { return (x, y) }
        }
        let screen = NSScreen.screens.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) } ?? NSScreen.main!
        let f = screen.visibleFrame
        return (f.midX, max(f.minY + 40, f.midY - (height - 2 * margin) / 2 - 60))
    }

    func windowDidMove(_ n: Notification) {
        guard panel.isVisible, !Demo.on else { return }
        UserDefaults.standard.set(panel.frame.midX, forKey: "midX")
        UserDefaults.standard.set(panel.frame.minY + margin, forKey: "bottom")
    }

    func windowDidResignKey(_ n: Notification) { if !Demo.behind { hide() } }
    @objc func spaceChanged() { if !Demo.behind { hide() } }

    // MARK: the player

    func fetchNow() {
        ask(["launcher", "status"]) { code, text in
            let was = self.now?.uri
            self.now = code == 0 ? Now(text) : nil
            self.statusBar?.update(self.now)
            if self.panel.isVisible {
                if was != self.now?.uri {
                    if self.home {
                        let on = self.results.indices.contains(self.picked) && self.picked > 0 ? self.results[self.picked] : nil
                        self.results = self.visibleRecent + self.playlists
                        self.picked = on.flatMap { h in self.results.firstIndex { $0.uri == h.uri && $0.section == h.section } } ?? 0
                    }
                    if was != nil { self.fetchLists() }
                }
                self.card.refresh()
            }
        }
    }

    /// Peek at the pasteboard on open for a Spotify link (ignoring links we just copied ourselves).
    func checkClipboard() {
        guard !Demo.on else { return }
        guard let raw = NSPasteboard.general.string(forType: .string)?.trimmingCharacters(in: .whitespacesAndNewlines),
              raw != lastCopiedLink,
              let uri = extractSpotifyLink(raw) else {
            clipboardHit = nil
            clipboardRaw = nil
            return
        }
        if clipboardRaw == uri, clipboardHit != nil { return }
        clipboardRaw = uri
        clipboardHit = nil
        ask(["launcher", "resolve", uri]) { code, text in
            guard self.clipboardRaw == uri, code == 0, let h = rows(text).first else { return }
            self.clipboardHit = h
            self.card.refresh()
        }
    }

    func openClipboardLink() {
        guard let h = clipboardHit else { return }
        clipboardHit = nil
        if h.opens {
            open(h)
        } else {
            ask(["launcher", "play", h.uri]) { code, text in
                if code == 0 { self.hide() } else { self.fail(text) }
            }
        }
    }

    func fetchLists() { ask(["launcher", "lists"]) { self.gotLists($0, $1) } }

    func gotLists(_ code: Int, _ text: String) {
        guard code == 0 else { return }
        let all = rows(text)
        playlists = all.filter { $0.section == "Your playlists" }
        recent = Array(all.filter { $0.section == "Recent" }.prefix(recentRows))
        if home {
            let on = results.indices.contains(picked) && picked > 0 ? results[picked] : nil
            results = visibleRecent + playlists
            picked = on.flatMap { h in results.firstIndex { $0.uri == h.uri && $0.section == h.section } } ?? 0
            note = results.isEmpty ? "nothing played yet. type to find something" : nil
            card.refresh()
        }
    }

    // MARK: searching

    func controlTextDidChange(_ n: Notification) {
        if field.stringValue.contains(where: \.isNewline) {
            field.stringValue = field.stringValue.components(separatedBy: .newlines).joined(separator: " ")
        }
        if showHelp { showHelp = false }
        if adding != nil { filterAdding() } else if inside != nil { filterList() } else { search() }
    }

    func search() {
        generation += 1
        pendingChoose = nil
        let g = generation, q = query
        pages = []
        note = nil
        picked = 0
        scroll = 0
        if q.isEmpty {
            results = visibleRecent + playlists
            (busy, moved, browsingHome) = (false, true, false)
            card.refresh()
            return
        }
        let filter = searchFilterInfo(q)
        let localMatch: [Hit]
        if extractSpotifyLink(q) != nil {
            localMatch = []
        } else if let f = filter {
            localMatch = f.label == "Playlists" && !f.term.isEmpty ? matching(f.term) : []
        } else {
            localMatch = matching(q)
        }
        results = localMatch
        if let f = filter, f.term.isEmpty {
            busy = false
            note = "type to search \(f.label.lowercased())…"
            card.refresh()
            return
        }
        busy = true
        card.refresh()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.14) {
            guard self.generation == g else { return }
            ask(["launcher", "search", q]) { code, text in
                guard self.generation == g else { return }
                self.busy = false
                let keep = self.results.indices.contains(self.picked) ? self.results[self.picked].uri : nil
                let remote = code == 0 ? rows(text) : []
                self.note = code == 0 ? nil : text
                self.results = localMatch + remote
                if self.results.isEmpty && self.note == nil { self.note = "no results" }
                self.scroll = 0
                self.pick(keep.flatMap { u in self.results.firstIndex { $0.uri == u } } ?? 0)
                if let pending = self.pendingChoose, pending.gen == g {
                    self.pendingChoose = nil
                    if !self.results.isEmpty {
                        self.choose(mode: pending.mode)
                    } else if let err = self.note {
                        self.fail(err)
                    }
                }
            }
        }
    }

    /// Up to 3 of your playlists that match the query, best score first.
    func matching(_ q: String) -> [Hit] {
        let scored = playlists.enumerated()
            .map { ($0.offset, matchScore(q, $0.element.name), $0.element) }
            .filter { $0.1 > 0 }
            .sorted { $0.1 != $1.1 ? $0.1 > $1.1 : $0.0 < $1.0 }
        return Array(scored.prefix(3).map(\.2))
    }

    // MARK: moving about

    var useGrid: Bool { !home && !(inside?.parent.isQueue ?? false) }

    /// Partition `results` into visual rows: column-major 2-column chunks (1..5 down the left,
    /// 6..10 down the right) for multi-item sections so `↓` moves straight down each column instead
    /// of zig-zagging left/right; full-width rows for solo sections (`top result`, `album`, `radio`)
    /// and sequential views (`up next`).
    func allVisualRows() -> [(indices: [Int], titled: Bool, full: Bool)] {
        var rows: [(indices: [Int], titled: Bool, full: Bool)] = []
        var i = 0
        while i < results.count {
            let sec = results[i].section
            var end = i + 1
            while end < results.count && results[end].section == sec { end += 1 }
            let count = end - i
            if useGrid && count >= 2 {
                let cap = max(1, Int((card.listRoom - (sec.isEmpty ? 0 : headH)) / hitH))
                var j = i
                while j < end {
                    let chunk = min(end - j, cap * 2)
                    let leftRows = (chunk + 1) / 2
                    for r in 0..<leftRows {
                        let leftIdx = j + r
                        let rightIdx = j + leftRows + r
                        let pair = rightIdx < j + chunk ? [leftIdx, rightIdx] : [leftIdx]
                        rows.append((pair, !sec.isEmpty && j == i && r == 0, false))
                    }
                    j += chunk
                }
            } else {
                for j in i..<end {
                    rows.append(([j], !sec.isEmpty && j == i, true))
                }
            }
            i = end
        }
        return rows
    }

    func shownRows(from: Int? = nil) -> [(indices: [Int], titled: Bool, full: Bool)] {
        let all = allVisualRows()
        guard !all.isEmpty else { return [] }
        let startIdx = from ?? scroll
        let startRow = all.firstIndex { $0.indices.contains(startIdx) } ?? 0
        let avail = card.listRoom
        var used: CGFloat = 0
        var out: [(indices: [Int], titled: Bool, full: Bool)] = []
        for r in startRow..<all.count {
            let row = all[r]
            let firstIdx = row.indices[0]
            let sec = results[firstIdx].section
            let titled = !sec.isEmpty && (r == startRow || results[all[r - 1].indices[0]].section != sec)
            used += hitH + (titled ? headH : 0)
            if used > avail + 0.5 && !out.isEmpty { break }
            out.append((row.indices, titled, row.full))
        }
        return out
    }

    /// Visible items in reading/index order (down column 1, then down column 2), matching `⌘1–⌘9`.
    func shown(from: Int? = nil) -> [(Int, Bool)] {
        shownRows(from: from)
            .flatMap { row in row.indices.enumerated().map { ($0.element, $0.offset == 0 && row.titled) } }
            .sorted { $0.0 < $1.0 }
    }

    func pick(_ i: Int) {
        picked = i
        moved = true
        if home { return card.refresh() }
        let all = allVisualRows()
        guard !all.isEmpty, let targetRow = all.firstIndex(where: { $0.indices.contains(i) }) else { return card.refresh() }
        var curRow = all.firstIndex(where: { $0.indices.contains(scroll) }) ?? 0
        if targetRow < curRow {
            scroll = all[targetRow].indices[0]
        } else {
            while curRow < targetRow && !shownRows(from: all[curRow].indices[0]).contains(where: { $0.indices.contains(i) }) {
                curRow += 1
            }
            scroll = all[curRow].indices[0]
        }
        card.refresh()
    }

    func scrollRows(by n: Int) -> Bool {
        let all = allVisualRows()
        guard !all.isEmpty else { return false }
        let curRow = all.firstIndex { $0.indices.contains(scroll) } ?? 0
        var maxRow = 0
        while maxRow + 1 < all.count && shownRows(from: all[maxRow].indices[0]).count < all.count - maxRow {
            maxRow += 1
        }
        let toRow = max(0, min(curRow + n, maxRow))
        let to = all[toRow].indices[0]
        guard to != scroll else { return false }
        scroll = to
        card.refresh()
        return true
    }

    func nextSection(back: Bool) {
        let starts = results.indices.filter { $0 == 0 || results[$0 - 1].section != results[$0].section }
        guard !starts.isEmpty else { return }
        if home { browsingHome = true }
        pick(back ? starts.last { $0 < picked } ?? starts.last! : starts.first { $0 > picked } ?? 0)
    }

    func openPicked() -> Bool {
        guard adding == nil, results.indices.contains(picked), results[picked].opens else { return false }
        if home { card.from = card.shelf.frame(picked) }
        open(results[picked])
        return true
    }

    func openNow() {
        guard let n = now, inside?.parent.uri != n.uri || adding != nil else { return }
        guard let h = n.hit, h.opens else { return say("episodes have no album or artists", "music.note.list", bad: true) }
        _ = stopAdding()
        guard inside?.parent.uri != n.uri else { return }
        if home { card.from = heroRect }
        open(h)
    }

    /// `⌘U`: open Up Next queue (or go back if already on it).
    func openQueue() {
        if inside?.parent.isQueue ?? false {
            _ = goBack()
            return
        }
        _ = stopAdding()
        showHelp = false
        let line = ["queue:", "Up Next", "Queue", "", "0", "", "Queue"].joined(separator: "\t")
        guard let h = Hit(Substring(line)) else { return }
        generation += 1
        let g = generation
        pages.append(Page(parent: h, was: snapshot))
        (results, listed) = ([], [])
        field.stringValue = ""
        setPlaceholder()
        (picked, scroll, note, busy) = (0, 0, nil, true)
        card.refresh()
        ask(["launcher", "upnext"]) { code, text in
            guard self.generation == g, self.inside?.parent.isQueue ?? false else { return }
            self.busy = false
            if code == 0 {
                self.listed = rows(text)
                if self.listed.isEmpty {
                    self.results = []
                    self.note = "queue empty"
                } else {
                    self.filterList()
                }
            } else {
                self.note = text
            }
            self.card.refresh()
        }
    }

    func openRadio(row: Bool = false) {
        guard adding == nil, let t = target(row: row) else { return }
        guard t.uri.hasPrefix("spotify:track:") else { return say("episodes have no radio", "antenna.radiowaves.left.and.right.slash", bad: true) }
        generation += 1
        let g = generation
        ask(["launcher", "radio", t.uri, t.cover]) { code, text in
            guard self.generation == g else { return }
            if code == 0, let station = rows(text).first {
                self.open(station)
            } else if code == 0 {
                self.say("no radio for this song", "exclamationmark.triangle.fill", bad: true)
            } else {
                self.fail(text)
            }
        }
    }

    func open(_ h: Hit) {
        generation += 1
        pendingChoose = nil
        showHelp = false
        let g = generation
        let song = inside.map(\.parent).flatMap { $0.isTrack ? $0.uri : nil }
        pages.append(Page(parent: h, was: snapshot))
        (results, listed) = ([], [])
        field.stringValue = ""
        setPlaceholder()
        (picked, scroll, note, busy) = (0, 0, nil, true)
        card.refresh()
        ask(["launcher", h.isTrack ? "song" : "songs", h.uri]) { code, text in
            guard self.generation == g, self.inside != nil else { return }
            self.busy = false
            if code == 0 {
                self.listed = rows(text)
                self.filterList()
                if let song, let i = self.results.firstIndex(where: { $0.uri == song }) { self.pick(i) }
            } else {
                self.note = text
            }
            self.card.refresh()
        }
    }

    func goBack() -> Bool {
        if showHelp { showHelp = false; card.refresh(); return true }
        if stopAdding() { return true }
        guard let p = pages.popLast() else { return false }
        restore(p.was)
        return true
    }

    func restore(_ s: Snapshot) {
        generation += 1
        pendingChoose = nil
        (results, listed, picked, scroll, note, busy) = (s.back, s.listed, s.picked, s.scroll, nil, false)
        field.stringValue = s.query
        field.currentEditor()?.selectedRange = NSRange(location: (s.query as NSString).length, length: 0)
        setPlaceholder()
        card.refresh()
    }

    func goHome() -> Bool {
        guard adding != nil || !pages.isEmpty || showHelp else { return false }
        reset()
        return true
    }

    func filterList() {
        guard !busy else { return }
        guard !listed.isEmpty else {
            if note == nil { note = (inside?.parent.isQueue ?? false) ? "queue empty" : "no songs" }
            card.refresh()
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
        card.refresh()
    }

    func toggleHelp() {
        showHelp.toggle()
        card.refresh()
    }

    // MARK: doing

    /// Play immediately (`⏎`), play next (`⇧⏎`), or add to end of queue (`⌘⏎`).
    func choose(queue: Bool) { choose(mode: queue ? .queue : .play) }

    func choose(mode: ChooseMode) {
        if adding != nil { return addPicked() }
        if inside?.parent.isQueue ?? false {
            guard results.indices.contains(picked) else { return }
            let h = results[picked]
            if mode != .play {
                let cmd = mode == .playNext ? "playnext" : "queue"
                ask(["launcher", cmd, h.uri]) { code, text in
                    if code == 0 {
                        self.say(mode == .playNext ? "playing \(h.name) next" : "added \(h.name) to queue",
                                 mode == .playNext ? "text.line.first.and.arrowtriangle.forward" : "text.line.last.and.arrowtriangle.forward")
                    } else {
                        self.fail(text)
                    }
                }
                return
            }
            let idx = max(0, h.number - 1)
            ask(["launcher", "jump", "\(idx)"]) { code, text in
                if code == 0 { self.hide() } else { self.fail(text) }
            }
            return
        }
        let local = results.indices.contains(picked) && results[picked].section == "Your playlists"
        if inside == nil && busy && !local {
            pendingChoose = (generation, mode)
            return
        }
        guard results.indices.contains(picked) else { return }
        let h = results[picked]
        let from = inside.map(\.parent).flatMap { $0.list && mode == .play && h.isTrack ? $0.uri : nil }
        let args: [String] = switch mode {
        case .queue: ["launcher", "queue", h.uri]
        case .playNext: ["launcher", "playnext", h.uri]
        case .play: from.map { ["launcher", "from", $0, h.uri] } ?? ["launcher", "play", h.uri]
        }
        ask(args) { code, text in
            if code == 0 {
                switch mode {
                case .play: self.hide()
                case .playNext: self.say("playing \(h.name) next", "text.line.first.and.arrowtriangle.forward")
                case .queue: self.say("added \(h.name) to queue", "text.line.last.and.arrowtriangle.forward")
                }
            } else {
                self.fail(text)
            }
        }
    }

    /// `⌥↑` / `⌥↓` inside Up Next: reorder a queued track.
    func reorderQueued(_ dir: Int) -> Bool {
        guard inside?.parent.isQueue ?? false, results.indices.contains(picked) else { return false }
        let h = results[picked]
        guard h.section == "Queued" else {
            say("only queued songs can be reordered", "arrow.up.arrow.down", bad: true)
            return true
        }
        let queuedCount = listed.filter { $0.section == "Queued" }.count
        let from = max(0, h.number - 1)
        let to = max(0, min(from + dir, queuedCount - 1))
        guard from != to else { return true }
        ask(["launcher", "move", "\(from)", "\(to)"]) { code, text in
            if code == 0 {
                ask(["launcher", "upnext"]) { c2, t2 in
                    guard self.inside?.parent.isQueue ?? false, c2 == 0 else { return }
                    self.listed = rows(t2)
                    self.filterList()
                    if let idx = self.results.firstIndex(where: { $0.section == "Queued" && $0.number == to + 1 }) {
                        self.pick(idx)
                    }
                }
            } else {
                self.fail(text)
            }
        }
        return true
    }

    /// `⌘1`–`⌘9`: immediately play (or toggle in `⌘P`) the Nth visible row.
    func quickPick(_ slot: Int) -> Bool {
        guard !home else { return false }
        let visible = shown()
        guard visible.indices.contains(slot) else { return false }
        pick(visible[slot].0)
        choose(mode: .play)
        return true
    }

    /// `⌘⌫` inside Up Next removes a queued track; anywhere else goes straight Home.
    func dequeuePicked() -> Bool {
        guard inside?.parent.isQueue ?? false, results.indices.contains(picked) else { return false }
        let h = results[picked]
        guard h.section == "Queued" else {
            say("only queued songs can be removed", "minus.circle", bad: true)
            return true
        }
        let idx = max(0, h.number - 1)
        ask(["launcher", "dequeue", "\(idx)"]) { code, text in
            if code == 0 {
                self.say("removed \(h.name)", "minus.circle")
                // refresh queue list in place
                ask(["launcher", "upnext"]) { c2, t2 in
                    guard self.inside?.parent.isQueue ?? false, c2 == 0 else { return }
                    self.listed = rows(t2)
                    self.filterList()
                }
            } else {
                self.fail(text)
            }
        }
        return true
    }

    func chooseBanner(queue: Bool) {
        guard let p = inside?.parent else { return choose(queue: queue) }
        ask(["launcher", queue ? "queue" : "play", p.uri]) { code, text in
            if code == 0 {
                if queue { self.say("added \(p.name) to queue", "text.line.last.and.arrowtriangle.forward") } else { self.hide() }
            } else {
                self.fail(text)
            }
        }
    }

    func copyLink(row: Bool = false) {
        let useRow = (row || !onHome || browsingHome) && results.indices.contains(picked)
        let uri = (useRow ? results[picked].uri : nil).flatMap { shareLink($0) != nil ? $0 : nil } ?? now?.uri
        guard let link = uri.flatMap(shareLink) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        lastCopiedLink = link
        say("link copied", "link")
    }

    func fail(_ text: String) { say(firstLine(text), "exclamationmark.triangle.fill", bad: true) }

    func say(_ text: String, _ symbol: String, bad: Bool = false) {
        toastGen += 1
        let g = toastGen
        toast = Toast(text: text, symbol: symbol, bad: bad)
        card.showToast(toast)
        DispatchQueue.main.asyncAfter(deadline: .now() + (bad ? 3 : 1.6)) {
            guard self.toastGen == g else { return }
            self.toast = nil
            self.card.showToast(nil)
        }
    }

    // MARK: liking, and adding to playlists

    func target(row: Bool = false, playing: Bool = false) -> (uri: String, name: String, liked: Bool, cover: String)? {
        if !playing, (row || !onHome || browsingHome), results.indices.contains(picked), results[picked].song {
            let h = results[picked]
            return (h.uri, h.name, h.liked, h.cover)
        }
        return now.map { ($0.uri, $0.name, $0.liked, $0.cover) }
    }

    func markLiked(_ uri: String, _ on: Bool) {
        for i in results.indices where results[i].uri == uri { results[i].liked = on }
        for i in adding?.was.back.indices ?? 0..<0 where adding!.was.back[i].uri == uri { adding!.was.back[i].liked = on }
        for i in listed.indices where listed[i].uri == uri { listed[i].liked = on }
        if now?.uri == uri { now?.liked = on }
        card.refresh()
    }

    func toggleLike(row: Bool = false, playing: Bool = false) {
        if !playing, adding != nil {
            if let r = results.firstIndex(where: { $0.uri == "liked" }) {
                pick(r)
                addPicked()
            }
            return
        }
        guard let t = target(row: row, playing: playing) else { return }
        guard t.uri.hasPrefix("spotify:track:") else { return say("episodes can't be liked", "heart.slash", bad: true) }
        let on = !t.liked
        markLiked(t.uri, on)
        if now?.uri == t.uri { card.pulse("like") }
        ask([on ? "add" : "remove", "liked", t.uri]) { code, text in
            if code == 0 {
                self.say(on ? "added to liked songs" : "removed from liked songs", on ? "heart.fill" : "heart.slash")
            } else {
                self.markLiked(t.uri, !on)
                self.fail(text)
            }
        }
    }

    func startAdding(row: Bool = false) {
        if stopAdding() { return }
        showHelp = false
        guard let t = target(row: row) else { return }
        let line = [t.uri, t.name, t.uri.hasPrefix("spotify:episode:") ? "add to a playlist" : "add to liked songs or a playlist", t.cover, "0", "", ""].joined(separator: "\t")
        guard var song = Hit(Substring(line)) else { return }
        song.liked = t.liked
        generation += 1
        adding = Adding(song: song, has: nil, was: snapshot, pages: pages)
        (pages, listed, busy, note) = ([], [], false, nil)
        field.stringValue = ""
        setPlaceholder()
        filterAdding()
        ask(["launcher", "has", t.uri]) { code, text in
            guard self.adding?.song.uri == t.uri else { return }
            self.adding?.has = code == 0 ? Set(text.split(separator: "\n").map(String.init)) : []
            self.card.refresh()
        }
    }

    func stopAdding() -> Bool {
        guard let a = adding else { return false }
        adding = nil
        pages = a.pages
        restore(a.was)
        return true
    }

    func filterAdding() {
        guard let a = adding else { return }
        let q = query
        let lists = playlists.filter { $0.editable && ($0.uri != "liked" || !a.song.uri.hasPrefix("spotify:episode:")) }
        results = q.isEmpty ? lists : lists.map { (matchScore(q, $0.name), $0) }.filter { $0.0 > 0 }.sorted { $0.0 > $1.0 }.map(\.1)
        (picked, scroll) = (0, 0)
        note = results.isEmpty ? "no playlist matches" : nil
        card.refresh()
    }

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
                self.say("already in \(p.name)", "checkmark.circle")
            } else if had {
                self.say("removed from \(p.name)", liked ? "heart.slash" : "minus.circle")
            } else {
                self.say("added to \(p.name)", liked ? "heart.fill" : "text.badge.plus")
            }
        }
    }

    func setHas(_ list: String, _ on: Bool) {
        guard adding != nil else { return }
        var h = adding!.has ?? []
        if on { h.insert(list) } else { h.remove(list) }
        adding!.has = h
        card.refresh()
    }

    func toggleShuffle() { setMode("shuffle") { $0.shuffle.toggle(); return $0.shuffle ? "on" : "off" } }
    func cycleRepeat() { setMode("repeat") { $0.repeatMode = ["off": "all", "all": "one"][$0.repeatMode] ?? "off"; return $0.repeatMode } }

    func setMode(_ mode: String, _ change: (inout Now) -> String) {
        guard var n = now else { return }
        let to = change(&n)
        now = n
        card.refresh()
        card.pulse(mode)
        ask(["set", "\(mode)=\(to)"])
    }

    func adjustVolume(_ delta: Int) {
        let cur = now?.volume ?? 100
        let next = max(0, min(100, cur + delta))
        now?.volume = next
        let sym = next == 0 ? "speaker.slash.fill" : next < 40 ? "speaker.wave.1.fill" : next < 75 ? "speaker.wave.2.fill" : "speaker.wave.3.fill"
        say("volume \(next)%", sym)
        ask(["set", "volume=\(delta >= 0 ? "+" : "")\(delta)"]) { _, _ in self.fetchNow() }
    }

    func togglePlay() {
        guard var n = now else { return }
        let paused = n.playing
        n.pos = Int(n.ratio * CGFloat(n.len))
        n.at = Date()
        n.playing.toggle()
        now = n
        statusBar?.update(now)
        card.refresh()
        ask(["set", "paused=\(paused ? "yes" : "no")"]) { _, _ in self.fetchNow() }
    }

    func skip(_ by: Int) {
        guard now != nil else { return }
        card.pulse(by < 0 ? "prev" : "next")
        ask([by < 0 ? "prev" : "next"]) { _, _ in self.fetchNow() }
    }

    func seek(_ secs: Int) {
        guard now != nil else { return }
        ask(["set", "seek=\(secs < 0 ? "-" : "+")\(abs(secs))"]) { _, _ in self.fetchNow() }
    }

    func seek(to: CGFloat) {
        guard var n = now else { return card.refresh() }
        n.pos = Int(CGFloat(n.len) * to)
        n.at = Date()
        now = n
        card.refresh()
        ask(["set", "seek=\(n.pos / 1000)"]) { _, _ in self.fetchNow() }
    }

    // MARK: keys

    func key(_ e: NSEvent) -> Bool {
        let m = e.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let (cmd, ctrl, opt, shift) = (m.contains(.command), m.contains(.control), m.contains(.option), m.contains(.shift))
        let editor = field.currentEditor() as? NSTextView
        let caretAtEnd = editor.map { $0.selectedRange.length == 0 && $0.selectedRange.location == ($0.string as NSString).length } ?? true
        let n = results.count
        let plain = !cmd && !ctrl && !opt && !shift
        let code = Int(e.keyCode)

        if showHelp {
            if code == kVK_Escape || (cmd && e.charactersIgnoringModifiers == "/") {
                toggleHelp()
                return true
            }
            if cmd && !ctrl && !opt && !shift && e.charactersIgnoringModifiers?.lowercased() == "w" { hide(); return true }
            if cmd && !ctrl && !opt && !shift && e.charactersIgnoringModifiers?.lowercased() == "q" { NSApp.terminate(nil); return true }
            toggleHelp()
            return true
        }

        if cmd || ctrl, let c = e.charactersIgnoringModifiers?.lowercased() {
            if cmd && !ctrl && !opt && !shift, c.count == 1, let d = Int(c), (1...9).contains(d), quickPick(d - 1) {
                return true
            }
            switch c {
            case "/" where cmd && !ctrl && !opt: toggleHelp(); return true
            case "[" where cmd && !ctrl && !opt && !shift: return goBack()
            case "u" where cmd && !ctrl && !opt && !shift: openQueue(); return true
            case "+" where cmd && !ctrl && !opt, "=" where cmd && !ctrl && !opt: adjustVolume(5); return true
            case "-" where cmd && !ctrl && !opt: adjustVolume(-5); return true
            case "n" where ctrl && !cmd && n > 0: if home { otherShelf() } else { move(1) }; return true
            case "p" where ctrl && !cmd && n > 0: if home { otherShelf() } else { move(-1) }; return true
            case "f" where ctrl && !cmd && home && n > 0: along(1); return true
            case "b" where ctrl && !cmd && home && n > 0: along(-1); return true
            case "s" where cmd && opt: toggleShuffle(); return true
            case "r" where cmd && opt: cycleRepeat(); return true
            case "l" where cmd && !ctrl && !opt: toggleLike(); return true
            case "p" where cmd && !ctrl && !opt: startAdding(); return true
            case "r" where cmd && !ctrl && !opt: openRadio(); return true
            case "o" where cmd && !ctrl && !opt && !shift: openNow(); return true
            case "o" where ctrl && !cmd: openNow(); return true
            case "c" where cmd && !ctrl && !opt && (editor?.selectedRange.length ?? 0) == 0: copyLink(); return true
            case "q" where cmd && !ctrl && !opt && !shift: NSApp.terminate(nil); return true
            case "w" where cmd && !ctrl && !opt: hide(); return true
            default: break
            }
        }
        switch code {
        case kVK_Escape where inside != nil && adding == nil && !field.stringValue.isEmpty: field.stringValue = ""; filterList()
        case kVK_Escape: if !goBack() { hide() }
        case kVK_Delete where cmd: if inside?.parent.isQueue ?? false { return dequeuePicked() } else { return goHome() }
        // never pop pages on key-repeat while holding backspace to clear text
        case kVK_Delete where !e.isARepeat && field.stringValue.isEmpty && inside != nil && adding == nil: return goBack()
        case kVK_UpArrow where opt && !cmd && (inside?.parent.isQueue ?? false): return reorderQueued(-1)
        case kVK_DownArrow where opt && !cmd && (inside?.parent.isQueue ?? false): return reorderQueued(1)
        case kVK_UpArrow where cmd && n > 0, kVK_DownArrow where cmd && n > 0:
            if home { browsingHome = true }
            pick(code == kVK_UpArrow ? 0 : n - 1)
        // home shelves
        case kVK_LeftArrow where home && n > 0 && plain, kVK_RightArrow where home && n > 0 && plain: along(code == kVK_LeftArrow ? -1 : 1)
        case kVK_UpArrow where home && n > 0, kVK_DownArrow where home && n > 0: otherShelf()
        case kVK_PageUp where home && n > 0, kVK_PageDown where home && n > 0: along(code == kVK_PageUp ? -5 : 5)
        case kVK_RightArrow where opt && !cmd && onHome: return openPicked()
        // lists
        case kVK_UpArrow where n > 0, kVK_DownArrow where n > 0: move(code == kVK_UpArrow ? -1 : 1)
        case kVK_PageUp where n > 0, kVK_PageDown where n > 0: page(code == kVK_PageUp ? -1 : 1)
        case kVK_Return where opt && !cmd && adding == nil, kVK_ANSI_KeypadEnter where opt && !cmd && adding == nil: return openPicked()
        case kVK_Return where shift && !cmd && !opt, kVK_ANSI_KeypadEnter where shift && !cmd && !opt: choose(mode: .playNext)
        case kVK_Return, kVK_ANSI_KeypadEnter: choose(mode: cmd ? .queue : .play)
        case kVK_Tab: nextSection(back: shift)
        case kVK_Space where field.stringValue.isEmpty && !cmd && !ctrl && adding != nil: addPicked()
        case kVK_Space where field.stringValue.isEmpty && !cmd && !ctrl: togglePlay()
        case kVK_LeftArrow where cmd && opt, kVK_RightArrow where cmd && opt: seek(code == kVK_LeftArrow ? -10 : 10)
        case kVK_LeftArrow where cmd && !shift, kVK_RightArrow where cmd && !shift: skip(code == kVK_LeftArrow ? -1 : 1)
        case kVK_RightArrow where caretAtEnd && !shift && !home: return openPicked()
        case kVK_LeftArrow where inside != nil && adding == nil && field.stringValue.isEmpty: return goBack()
        default: return false
        }
        return true
    }

    func move(_ by: Int) { pick((picked + by + results.count) % results.count) }

    func along(_ by: Int) {
        guard let s = shelves.first(where: { $0.contains(picked) }) else { return }
        browsingHome = true
        pick(max(s.lowerBound, min(picked + by, s.upperBound - 1)))
    }

    func otherShelf() {
        let all = shelves
        guard all.count > 1, let s = all.firstIndex(where: { $0.contains(picked) }) else { return }
        selectShelf(1 - s)
    }

    func selectShelf(_ s: Int) {
        let all = shelves
        guard all.indices.contains(s) else { return }
        browsingHome = true
        pick(card.shelf.across(from: picked, to: s))
    }

    func page(_ dir: Int) {
        let step = max(shown().count - 1, 1)
        pick(max(0, min(picked + dir * step, results.count - 1)))
    }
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

@main
enum Main {
    @MainActor static let launcher = Launcher()
    @MainActor static func main() {
        let app = NSApplication.shared
        app.delegate = launcher
        app.setActivationPolicy(.accessory)
        app.run()
    }
}
