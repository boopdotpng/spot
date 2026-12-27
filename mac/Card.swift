// The card: where everything on it goes, its words, and the mouse. Back to front it's the ambient
// orb light (LayerView), the words (Words, drawn once per change), the artwork, shelf and
// progress (LayerView), then the buttons, the search field, and a subtle frosted toast.

import AppKit

// MARK: sizes

let width: CGFloat = 580  // the card's
let margin: CGFloat = 34  // around the card, for its shadow
let height: CGFloat = 336 + 2 * margin
let corner: CGFloat = 22
let barH: CGFloat = 46
let footH: CGFloat = 46
let footTop = height - 2 * margin - footH
let shelfTop: CGFloat = 152  // home: compact hero above, single clean cover shelf under
let heroRect = CGRect(x: 22, y: 58, width: 80, height: 80)
let heroX: CGFloat = 118
let bannerH: CGFloat = 56  // compact header banner inside an album, playlist, artist, queue, or ⌘P
let bannerArtRect = CGRect(x: 22, y: barH + 7, width: 42, height: 42)
let listX: CGFloat = 12
let gridGap: CGFloat = 8
let hitH: CGFloat = 36
let headH: CGFloat = 20
let thumb: CGFloat = 28
let recentRows = 30

// MARK: views

/// The words and shapes, drawn when something changes and never for motion.
final class Words: NSView {
    weak var card: Card?
    override var isFlipped: Bool { true }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
    override func draw(_ dirty: NSRect) { card?.drawWords() }
}

/// One of the buttons: a symbol, clicks going through to the card.
final class Glyph: NSImageView {
    var name: String?
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
}

/// Subtle glass-matched status pill over the bottom of the list area.
final class ToastView: NSView {
    var toast: Toast? { didSet { needsDisplay = true } }
    var dark = true
    override var isFlipped: Bool { true }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }

    static let font = NSFont.systemFont(ofSize: 12.5, weight: .medium)
    static func size(_ t: Toast) -> NSSize {
        NSSize(width: min(ceil((t.text as NSString).size(withAttributes: [.font: font]).width) + 52, width - 80) + 20, height: 32 + 20)
    }

    override func draw(_ dirty: NSRect) {
        guard let t = toast else { return }
        let r = bounds.insetBy(dx: 10, dy: 10)
        let pill = NSBezierPath(roundedRect: r, xRadius: r.height / 2, yRadius: r.height / 2)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.24)
        shadow.shadowBlurRadius = 10
        shadow.shadowOffset = NSSize(width: 0, height: -2)
        shadow.set()
        NSColor(white: dark ? 0.14 : 0.96, alpha: 0.92).setFill()
        pill.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSColor(white: dark ? 1 : 0, alpha: dark ? 0.16 : 0.12).setStroke()
        pill.lineWidth = 0.75
        pill.stroke()
        let ink = NSColor(white: dark ? 0.96 : 0.10, alpha: 1)
        let tint = t.bad
            ? NSColor(srgbRed: 0.95, green: 0.32, blue: 0.30, alpha: 1)
            : t.symbol.hasPrefix("heart.fill") ? NSColor(srgbRed: 0.96, green: 0.30, blue: 0.50, alpha: 1) : ink
        let cfg = NSImage.SymbolConfiguration(pointSize: 12, weight: .semibold).applying(.init(paletteColors: [tint]))
        if let img = NSImage(systemSymbolName: t.symbol, accessibilityDescription: nil)?.withSymbolConfiguration(cfg) {
            img.draw(in: NSRect(x: r.minX + 21 - img.size.width / 2, y: r.midY - img.size.height / 2, width: img.size.width, height: img.size.height))
        }
        let para = NSMutableParagraphStyle()
        para.lineBreakMode = .byTruncatingTail
        NSAttributedString(string: t.text, attributes: [.font: ToastView.font, .foregroundColor: ink, .paragraphStyle: para])
            .draw(with: NSRect(x: r.minX + 35, y: r.midY - 8, width: r.width - 48, height: 16), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }
}

final class Card: NSView {
    weak var launcher: Launcher!
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }

    private let under = LayerView(frame: .zero)
    private let scrim = CALayer()
    private let ambient: AmbientLight
    private let mark = CALayer()
    private let hoverMark = CALayer()
    private let words = Words()
    private let over = LayerView(frame: .zero)
    let playing = Artwork()
    let bannerArt = Artwork()
    let shelf = Shelf(width: width)
    let progress = Progress()
    private var glyphs: [String: Glyph] = [:]
    let toast = ToastView()
    private var light: Light?
    private var blanks: [Bool: CGImage] = [:]
    /// Where a banner cover springs from when opened off a shelf.
    var from: CGRect?

    override init(frame: NSRect) {
        ambient = AmbientLight(frame: CGRect(origin: .zero, size: frame.size))
        super.init(frame: frame)
        for v in [under, words, over] {
            v.frame = bounds
            addSubview(v)
        }
        words.wantsLayer = true
        words.card = self
        scrim.frame = under.bounds
        under.base.addSublayer(scrim)
        under.base.addSublayer(ambient.root)
        for l in [hoverMark, mark] {
            l.cornerRadius = 8
            under.base.addSublayer(l)
        }
        for l in [shelf.root, playing.root, bannerArt.root, progress.root] { over.base.addSublayer(l) }
        bannerArt.root.opacity = 0
        for (k, name) in ["shuffle": "Shuffle", "repeat": "Repeat", "next": "Next song", "prev": "Previous song", "play": "Play or pause", "like": "Like", "queue": "Up Next"] {
            let g = Glyph(frame: .zero)
            g.imageScaling = .scaleNone
            g.imageAlignment = .alignCenter
            g.isHidden = true
            g.setAccessibilityLabel(name)
            addSubview(g)
            glyphs[k] = g
        }
        toast.wantsLayer = true
        toast.alphaValue = 0
        addSubview(toast)
    }
    required init?(coder: NSCoder) { fatalError() }

    // MARK: colors

    var dark: Bool { launcher?.dark ?? true }
    private var strong: Bool { NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast }
    func ink(_ rank: Int) -> NSColor {
        let a = strong ? [1, 0.86, 0.74] : dark ? [0.97, 0.72, 0.50] : [0.90, 0.64, 0.48]
        return NSColor(white: dark ? 1 : 0, alpha: a[rank - 1])
    }
    var accent: NSColor {
        guard let l = light else { return ink(1) }
        return dark ? l.glow : l.inked
    }

    var listTop: CGFloat {
        (launcher?.header != nil) ? (barH + bannerH + 4) : (barH + 4)
    }

    var listRoom: CGFloat { footTop - listTop - 4 }

    var bannerPlayRect: NSRect {
        NSRect(x: width - 22 - 68, y: barH + (bannerH - 26) / 2, width: 68, height: 26)
    }

    /// Pill tabs above the single Home shelf (`recent` / `playlists`).
    func shelfTabRects(_ l: Launcher) -> [(Int, String, NSRect)] {
        guard l.home, !l.shelves.isEmpty else { return [] }
        let font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        var x = Shelf.lead
        let y = shelfTop + 3
        return l.shelves.enumerated().map { idx, range in
            let title = l.results[range.lowerBound].section == "Recent" ? "recent" : "playlists"
            let w = ceil((title as NSString).size(withAttributes: [.font: font]).width) + 20
            defer { x += w + 6 }
            return (idx, title, NSRect(x: x, y: y, width: w, height: 22))
        }
    }

    // MARK: laying it out

    func refresh(animated: Bool = true) {
        guard let l = launcher, l.panel != nil else { return }
        let animated = animated && l.panel.isVisible
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let home = l.home, dark = self.dark, help = l.showHelp
        let blank = blanks[dark] ?? blankCover(dark: dark)
        blanks[dark] = blank
        over.isHidden = help

        // playing artwork: hero on home, compact thumb at footer elsewhere
        let mini = CGRect(x: 18, y: footTop + 8, width: 30, height: 30)
        playing.place(home ? heroRect : mini, animated: animated)
        playing.show(l.now?.cover ?? "", l.now.flatMap { l.covers.image($0.cover, .big) }, blank: blank, round: false, dark: dark, animated: animated)
        ease2(playing.root, help ? 0 : (home || l.now != nil ? 1 : 0), animated ? 0.15 : 0)

        // compact banner artwork inside pages / adding mode
        let header = (!home && !help) ? l.header : nil
        if let f = from {
            bannerArt.place(f, animated: false)
            from = nil
        }
        bannerArt.place(bannerArtRect, animated: animated)
        if let h = header, !h.isQueue {
            bannerArt.show(h.art, l.covers.image(h.art, .big), blank: blank, round: h.round, dark: dark, animated: animated)
            ease2(bannerArt.root, 1, animated ? 0.15 : 0)
        } else {
            ease2(bannerArt.root, 0, animated ? 0.12 : 0)
        }

        // single clean cover shelf on home
        ease2(shelf.root, home && !help ? 1 : 0, animated ? 0.15 : 0)
        glide(shelf.root, "position.y", NSNumber(value: Double((height - 2 * margin) / 2 + (home ? 0 : 14))), animated: animated)
        if home && !help {
            let (h, badge): (Int?, Bool) = if case .shelf(let i, let b) = spot { (i, b) } else { (nil, false) }
            shelf.set(l.results, shelves: l.shelves, picked: l.picked, moved: l.moved, hover: h, badge: badge, covers: l.covers,
                      ink1: ink(1), accent: accent, blank: blank, animated: animated)
        }

        // drifting ambient orb lighting (follows playing track at home, highlighted result/header elsewhere)
        let pickedHit = (!home && l.results.indices.contains(l.picked)) ? l.results[l.picked] : nil
        let lightURL = home ? (l.now?.cover ?? "") : (l.header?.art.isEmpty == false ? l.header!.art : pickedHit?.art ?? l.now?.cover ?? "")
        let lightWas = light
        if let new = l.covers.light(lightURL) { light = new } else if l.covers.dark(lightURL) && !l.busy { light = nil }
        ambient.set(light, dark: dark, animated: animated, slow: home)
        if light !== lightWas { l.tintShadow(light?.glow) }
        let solid = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        scrim.backgroundColor = CGColor(gray: dark ? 0.06 : 0.97, alpha: solid ? 1 : dark ? 0.46 : 0.62)
        let bloomColor = light?.gray ?? true ? NSColor(white: 0.92, alpha: 1) : light!.glow
        playing.tint(bloomColor, halo: home ? (dark ? 0.16 : 0.10) : 0)
        bannerArt.tint(bloomColor, halo: dark ? 0.16 : 0.10)

        // list selection & hover highlights
        let rects = (home || help) ? [] : rowRects()
        mark.backgroundColor = (light == nil ? ink(1).withAlphaComponent(0.13) : accent.withAlphaComponent(dark ? 0.28 : 0.18)).cgColor
        hoverMark.backgroundColor = ink(1).withAlphaComponent(0.07).cgColor
        let on = rects.first { $0.0 == l.picked }?.2
        if let r = on {
            let wasOff = mark.isHidden
            mark.isHidden = false
            mark.bounds = CGRect(origin: .zero, size: r.size)
            glide(mark, "position", boxed(CGPoint(x: r.midX, y: r.midY)), animated: animated && !wasOff, stiffness: 700, damping: 46)
        } else {
            mark.isHidden = true
        }
        let hot = hoverRow(spot).flatMap { i in rects.first { $0.0 == i && i != l.picked }?.2 }
        hoverMark.isHidden = hot == nil
        if let r = hot { hoverMark.frame = r }

        syncButtons()
        updateProgress()
        words.needsDisplay = true
    }

    private func ease2(_ l: CALayer, _ to: Float, _ secs: CFTimeInterval) {
        if l.opacity != to { ease(l, "opacity", to, secs) }
    }

    func halt() {
        ambient.halt()
        playing.calm()
        progress.halt()
        shelf.rewind()
    }

    func hear(_ l: [Int]) {
        ambient.hear(l)
    }

    // MARK: progress

    var scrub: CGFloat?

    func updateProgress() {
        guard let l = launcher else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let r = l.home ? CGRect(x: heroX, y: 90, width: width - 22 - heroX, height: 3.5) : CGRect(x: 0, y: footTop, width: width, height: 2)
        progress.root.isHidden = l.now == nil || l.showHelp
        progress.color(accent, ink: ink(1))
        let at = scrub ?? l.now?.ratio ?? 0
        let left = l.now.flatMap { n in n.playing && scrub == nil && !l.closed ? Double(n.len) / 1000 * Double(1 - at) : nil }
        progress.run(r, at: at, left: left, held: spot == .progress || scrub != nil)
        progress.time.root.isHidden = !l.home || l.showHelp
        progress.time.root.position = CGPoint(x: heroX, y: 96)
        progress.time.ink(ink(2))
        tick()
    }

    func tick() {
        guard let n = launcher?.now else { return }
        progress.time.say(mmss(Int(CGFloat(n.len) * (scrub ?? n.ratio))))
    }

    // MARK: buttons

    var buttons: [(NSRect, String)] {
        if launcher?.home ?? true {
            let y: CGFloat = 123
            func at(_ x: CGFloat, _ r: CGFloat) -> NSRect { NSRect(x: x - r, y: y - r, width: 2 * r, height: 2 * r) }
            return [(at(heroX + 12, 13), "prev"), (at(heroX + 45, 15), "play"), (at(heroX + 78, 13), "next"),
                    (at(width - 22 - 102, 13), "shuffle"), (at(width - 22 - 70, 13), "repeat"),
                    (at(width - 22 - 38, 13), "like"), (at(width - 22 - 10, 13), "queue")]
        }
        return ["queue", "like", "repeat", "shuffle", "next", "play", "prev"].enumerated().map { i, k in
            (NSRect(x: width - 14 - 27 * CGFloat(i + 1), y: footTop + footH / 2 - 13, width: 26, height: 26), k)
        }
    }

    func syncButtons() {
        guard let l = launcher else { return }
        for (r, k) in buttons {
            guard let g = glyphs[k] else { continue }
            guard let n = l.now, !l.showHelp else { g.isHidden = true; continue }
            g.isHidden = false
            g.frame = r
            let (name, on) = switch k {
            case "shuffle": ("shuffle", n.shuffle)
            case "repeat": (n.repeatMode == "one" ? "repeat.1" : "repeat", n.repeatMode != "off")
            case "next": ("forward.fill", true)
            case "prev": ("backward.fill", true)
            case "like": (n.liked ? "heart.fill" : "heart", n.liked)
            case "queue": ("list.bullet", l.inside?.parent.isQueue ?? false)
            default: (n.playing ? "pause.fill" : "play.fill", true)
            }
            let size: CGFloat = k == "play" && l.home ? 13.5 : 12.5
            g.contentTintColor = k == "play" && l.home
                ? (dark ? NSColor(white: 0.06, alpha: 1) : .white)
                : ["shuffle", "repeat", "like", "queue"].contains(k) ? (on ? accent : ink(3)) : ink(1)
            let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: .semibold))
            g.image = img
            g.name = name
        }
    }

    func pulse(_ k: String) {
        guard let g = glyphs[k], !g.isHidden, !still, let layer = g.layer else { return }
        let a = CASpringAnimation(keyPath: "transform.scale")
        (a.mass, a.stiffness, a.damping) = (1, 520, 22)
        (a.fromValue, a.toValue) = (1.18, 1.0)
        a.duration = a.settlingDuration
        layer.add(a, forKey: "pulse")
    }

    func showToast(_ t: Toast?) {
        if let t {
            let s = ToastView.size(t)
            toast.frame = NSRect(x: ((width - s.width) / 2).rounded(), y: footTop - s.height - 2, width: s.width, height: s.height)
            toast.dark = dark
            toast.toast = t
        }
        NSAnimationContext.runAnimationGroup { c in
            c.duration = t == nil ? 0.22 : 0.10
            toast.animator().alphaValue = t == nil ? 0 : 1
        }
    }

    // MARK: the mouse

    func rowRects() -> [(Int, Bool, NSRect)] {
        guard let l = launcher else { return [] }
        var y = listTop
        var out: [(Int, Bool, NSRect)] = []
        let fullW = width - 2 * listX
        let colW = (fullW - gridGap) / 2
        for row in l.shownRows() {
            if row.titled { y += headH }
            for (col, idx) in row.indices.enumerated() {
                let r = row.full
                    ? NSRect(x: listX, y: y, width: fullW, height: hitH)
                    : NSRect(x: listX + CGFloat(col) * (colW + gridGap), y: y, width: colW, height: hitH)
                out.append((idx, col == 0 && row.titled, r))
            }
            y += hitH
        }
        return out
    }

    enum Spot: Equatable { case none, shelfTab(Int), shelf(Int, Bool), row(Int), cover(Int), open(Int), bannerPlay, now, back, progress, button(String), helpToggle, clip }
    var spot: Spot = .none

    var numbered: Bool { launcher?.inside?.parent.uri.hasPrefix("spotify:album:") ?? false }

    func thumbRect(_ r: NSRect) -> NSRect { NSRect(x: r.minX + (r.width < 340 ? 7 : 10), y: r.midY - thumb / 2, width: thumb, height: thumb) }
    func chevronRect(_ r: NSRect) -> NSRect { NSRect(x: r.maxX - (r.width < 340 ? 22 : 30), y: r.minY, width: r.width < 340 ? 22 : 30, height: r.height) }

    private func nowRects(_ l: Launcher) -> [NSRect] {
        guard let n = l.now, l.adding == nil, !l.showHelp else { return [] }
        func wide(_ s: String, _ f: NSFont) -> CGFloat { ceil((s as NSString).size(withAttributes: [.font: f]).width) }
        if l.home {
            let w = width - 22 - heroX
            return [heroRect, NSRect(x: heroX, y: 56, width: w, height: 28)]
        }
        let words = max(wide(n.name, .systemFont(ofSize: 12.5, weight: .semibold)), wide(n.artists, .systemFont(ofSize: 11)))
        return [NSRect(x: 18, y: footTop + 6, width: min(58 + words, buttons.last!.0.minX - 10) - 18, height: 34)]
    }

    var clipPillRect: NSRect {
        guard let h = launcher?.clipboardHit, launcher?.home ?? false else { return .zero }
        let label = "link: \(h.name)"
        let w = min(ceil((label as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 11, weight: .medium)]).width) + 32, 190)
        return NSRect(x: width - 16 - w, y: (barH - 24) / 2, width: w, height: 24)
    }

    func spot(at p: NSPoint) -> Spot {
        guard let l = launcher else { return .none }
        if l.showHelp {
            if NSMouseInRect(p, NSRect(x: 10, y: 4, width: 36, height: 38), true) { return .back }
            return .none
        }
        if l.home, l.clipboardHit != nil, NSMouseInRect(p, clipPillRect, true) { return .clip }
        if l.now != nil {
            if let (_, k) = buttons.first(where: { NSMouseInRect(p, $0.0, true) }) { return .button(k) }
            if NSMouseInRect(p, progress.rect.insetBy(dx: 0, dy: l.home ? -8 : -4), true) { return .progress }
            if nowRects(l).contains(where: { NSMouseInRect(p, $0, true) }) { return .now }
        }
        if l.home {
            if NSMouseInRect(p, NSRect(x: width - 86, y: footTop + 9, width: 70, height: 28), true) { return .helpToggle }
            if let (idx, _, _) = shelfTabRects(l).first(where: { NSMouseInRect(p, $0.2, true) }) { return .shelfTab(idx) }
            return shelf.hit(p, hits: l.results).map { .shelf($0.0, $0.1) } ?? .none
        }
        if l.header != nil && NSMouseInRect(p, NSRect(x: 10, y: 4, width: 36, height: 38), true) { return .back }
        if let h = l.header, l.adding == nil, !h.isQueue, !h.isTrack,
           NSMouseInRect(p, bannerPlayRect, true) || NSMouseInRect(p, bannerArtRect, true) {
            return .bannerPlay
        }
        if let (i, _, r) = rowRects().first(where: { NSMouseInRect(p, $0.2, true) }) {
            if l.adding != nil { return .row(i) }
            if !numbered && NSMouseInRect(p, thumbRect(r).insetBy(dx: -6, dy: -4), true) { return .cover(i) }
            if l.results[i].opens && NSMouseInRect(p, chevronRect(r), true) { return .open(i) }
            return .row(i)
        }
        return .none
    }

    func hoverRow(_ s: Spot) -> Int? {
        switch s {
        case .row(let i), .cover(let i), .open(let i), .shelf(let i, _): i
        default: nil
        }
    }

    func trackMouse(_ p: NSPoint? = nil) {
        guard let w = window else { return }
        let s = spot(at: p ?? convert(w.mouseLocationOutsideOfEventStream, from: nil))
        guard s != spot else { return }
        spot = s
        refresh()
        (s == .none ? NSCursor.arrow : NSCursor.pointingHand).set()
    }

    override func updateTrackingAreas() {
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with e: NSEvent) { trackMouse(convert(e.locationInWindow, from: nil)) }

    override func mouseExited(with e: NSEvent) {
        spot = .none
        NSCursor.arrow.set()
        refresh()
    }

    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        let queue = e.modifierFlags.contains(.command)
        if e.modifierFlags.contains(.control), let m = menu(for: e) {
            NSMenu.popUpContextMenu(m, with: e, for: self)
            return
        }
        let s = spot(at: p)
        if e.clickCount > 1 {
            switch s {
            case .none, .button, .progress: break
            default: return
            }
        }
        switch s {
        case .shelfTab(let idx):
            launcher.selectShelf(idx)
            trackMouse(p)
        case .cover(let i), .shelf(let i, true):
            launcher.browsingHome = true
            launcher.pick(i)
            launcher.choose(queue: queue)
        case .open(let i):
            launcher.pick(i)
            _ = launcher.openPicked()
            trackMouse(p)
        case .row(let i) where launcher.adding != nil:
            launcher.pick(i)
            launcher.addPicked()
        case .row(let i), .shelf(let i, false):
            if launcher.home { launcher.browsingHome = true }
            launcher.pick(i)
            let h = launcher.results[i]
            if h.opens && !h.isTrack && !queue && !(launcher.inside?.parent.isQueue ?? false) {
                _ = launcher.openPicked()
                trackMouse(p)
            } else {
                launcher.choose(queue: queue)
            }
        case .bannerPlay:
            launcher.chooseBanner(queue: queue)
        case .now:
            launcher.openNow()
            trackMouse(p)
        case .back:
            if launcher.showHelp { launcher.toggleHelp() } else { _ = launcher.goBack() }
            trackMouse(p)
        case .helpToggle:
            launcher.toggleHelp()
        case .clip:
            launcher.openClipboardLink()
            trackMouse(p)
        case .progress:
            scrub(to: p)
        case .button(let k):
            switch k {
            case "shuffle": launcher.toggleShuffle()
            case "repeat": launcher.cycleRepeat()
            case "next": launcher.skip(1)
            case "prev": launcher.skip(-1)
            case "like": launcher.toggleLike(playing: true)
            case "queue": launcher.openQueue()
            default: launcher.togglePlay()
            }
        case .none:
            window?.performDrag(with: e)
        }
    }

    private func scrub(to p: NSPoint) {
        scrub = max(0, min((p.x - progress.rect.minX) / progress.rect.width, 1))
        updateProgress()
    }

    override func mouseDragged(with e: NSEvent) {
        if scrub != nil { scrub(to: convert(e.locationInWindow, from: nil)) }
    }

    override func mouseUp(with e: NSEvent) {
        guard let to = scrub else { return }
        scrub = nil
        launcher.seek(to: to)
    }

    override func otherMouseDown(with e: NSEvent) {
        if e.buttonNumber == 3, launcher.goBack() { trackMouse() }
    }

    override func menu(for e: NSEvent) -> NSMenu? {
        guard launcher.adding == nil, !launcher.showHelp, let i = hoverRow(spot(at: convert(e.locationInWindow, from: nil))) else { return nil }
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
        add("play", "play.fill", "\r") { l.choose(mode: .play) }
        add("play next", "text.line.first.and.arrowtriangle.forward", "\r", .shift) { l.choose(mode: .playNext) }
        add("add to queue", "text.line.last.and.arrowtriangle.forward", "\r", .command) { l.choose(mode: .queue) }
        if h.song {
            m.addItem(.separator())
            if h.isTrack {
                add(h.liked ? "remove from liked songs" : "add to liked songs", h.liked ? "heart.slash" : "heart", "l", .command) { l.toggleLike(row: true) }
            }
            add("add to playlist…", "text.badge.plus", "p", .command) { l.startAdding(row: true) }
            if h.isTrack {
                add("go to song radio", "dot.radiowaves.left.and.right", "r", .command) { l.openRadio(row: true) }
            }
        }
        if h.opens {
            add(h.isTrack ? "album, artists and radio" : "open", "chevron.right", "\r", .option) {
                _ = l.openPicked()
                self.trackMouse()
            }
        }
        if shareLink(h.uri) != nil {
            m.addItem(.separator())
            add("copy link", "link", "c", .command) { l.copyLink(row: true) }
        }
        return m
    }

    private var scrolled: CGFloat = 0
    private var across: CGFloat = 0
    private var swiped = false

    override func scrollWheel(with e: NSEvent) {
        guard let l = launcher, !l.showHelp else { return }
        if l.home {
            let k: CGFloat = e.hasPreciseScrollingDeltas ? 1 : 24
            let d = abs(e.scrollingDeltaX) > abs(e.scrollingDeltaY) ? e.scrollingDeltaX : e.scrollingDeltaY
            let p = convert(e.locationInWindow, from: nil)
            if d != 0, shelf.scroll(at: p, by: -d * k) {
                l.moved = false
                spot = spot(at: p)
                refresh()
            }
            return
        }
        if e.phase == .began { (across, scrolled, swiped) = (0, 0, false) }
        if e.momentumPhase != [] && swiped { return }
        if e.hasPreciseScrollingDeltas && e.momentumPhase == [] {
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

    // MARK: words

    func drawWords() {
        guard let l = launcher else { return }
        // top bar icon, optional filter/clipboard badge, & subtle divider
        if l.header != nil || l.showHelp {
            drawCentered(symbol("chevron.left", 15, .semibold, ink(spot == .back ? 1 : 2)), at: NSPoint(x: 28, y: barH / 2 + 0.5))
        } else {
            drawCentered(symbol("magnifyingglass", 15.5, .medium, l.busy ? accent : ink(2)), at: NSPoint(x: 28, y: barH / 2 + 0.5))
        }
        if !l.showHelp && l.inside == nil && l.adding == nil {
            if let f = searchFilterInfo(l.query) {
                let label = f.label.lowercased()
                let w = ceil((label as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 11, weight: .semibold)]).width) + 18
                let r = NSRect(x: width - 16 - w, y: (barH - 22) / 2, width: w, height: 22)
                accent.withAlphaComponent(dark ? 0.22 : 0.16).setFill()
                NSBezierPath(roundedRect: r, xRadius: 11, yRadius: 11).fill()
                draw(label, at: NSRect(x: r.minX, y: r.minY + 4, width: r.width, height: 14), size: 11, weight: .semibold, color: accent, align: .center)
            } else if l.home, let h = l.clipboardHit {
                let r = clipPillRect
                let pill = NSBezierPath(roundedRect: r, xRadius: 12, yRadius: 12)
                accent.withAlphaComponent(spot == .clip ? (dark ? 0.34 : 0.24) : (dark ? 0.20 : 0.14)).setFill()
                pill.fill()
                drawCentered(symbol("link", 10.5, .semibold, accent), at: NSPoint(x: r.minX + 13, y: r.midY))
                draw("link: \(h.name)", at: NSRect(x: r.minX + 23, y: r.minY + 5, width: r.width - 30, height: 14), size: 11, weight: .medium, color: ink(1))
            }
        }
        drawHairline(y: barH)

        if l.showHelp {
            drawHelp()
            return
        }
        if l.home {
            drawHero(l)
            drawHomeTabs(l)
            drawHomeFooter(l)
        } else {
            if let h = l.header { drawBanner(l, h) }
            drawRows(l)
            drawFoot(l)
        }
        if let n = l.note { drawNote(l, n) }
    }

    private func drawHairline(y: CGFloat, inset: CGFloat = 0) {
        ink(1).withAlphaComponent(dark ? 0.10 : 0.08).setFill()
        NSRect(x: inset, y: y, width: width - 2 * inset, height: 0.75).fill()
    }

    /// Home hero: single-line title on the left, artist link on the right, scrubber + controls under.
    private func drawHero(_ l: Launcher) {
        let maxW = width - 22 - heroX
        guard let n = l.now else {
            draw("nothing playing", at: NSRect(x: heroX, y: 74, width: maxW, height: 22), size: 18, weight: .bold, color: ink(1))
            draw(l.note == nil ? "pick a cover below, or type to search spotify." : "starting spot…", at: NSRect(x: heroX, y: 100, width: maxW, height: 18), size: 12.5, weight: .regular, color: ink(2))
            return
        }
        let hot = spot == .now, opens = n.hit?.opens ?? false
        let rightEdge = width - 22
        let chevW: CGFloat = opens ? 13 : 0
        let capW: CGFloat = (opens && hot) ? capWidth("⌘o") + 6 : 0
        let artistFont = NSFont.systemFont(ofSize: 13, weight: .medium)
        let titleFont = NSFont.systemFont(ofSize: 18, weight: .bold)
        let artistNat = ceil((n.artists as NSString).size(withAttributes: [.font: artistFont]).width)
        let titleNat = ceil((n.name as NSString).size(withAttributes: [.font: titleFont]).width)
        let gap: CGFloat = 14
        let artistSpace: CGFloat
        if titleNat + gap + artistNat + chevW + capW <= maxW {
            artistSpace = artistNat
        } else {
            artistSpace = min(artistNat, max(70, maxW * 0.38 - chevW - capW))
        }
        let titleW = max(80, maxW - gap - artistSpace - chevW - capW)
        draw(n.name, at: NSRect(x: heroX, y: 58, width: titleW, height: 23), size: 18, weight: .bold, color: ink(1))

        let artistRight = rightEdge - chevW
        draw(n.artists, at: NSRect(x: artistRight - artistSpace, y: 62, width: artistSpace, height: 17), size: 13, weight: .medium, color: ink(hot ? 1 : 2), align: .right)
        if opens {
            drawCentered(symbol("chevron.right", 9.5, .semibold, ink(hot ? 1 : 3)), at: NSPoint(x: rightEdge - 4, y: 70.5))
            if hot { drawCap("⌘o", right: artistRight - artistSpace - 6, midY: 70.5) }
        }

        draw(mmss(n.len), at: NSRect(x: rightEdge - 54, y: 95.5, width: 54, height: 14), size: 10.5, weight: .medium, color: ink(2), align: .right, mono: true)
        accent.setFill()
        NSBezierPath(ovalIn: buttons.first { $0.1 == "play" }!.0).fill()
    }

    /// Clean AppKit-drawn tab pills (`Recent` / `Playlists`) above the single cover shelf.
    private func drawHomeTabs(_ l: Launcher) {
        let tabs = shelfTabRects(l)
        guard !tabs.isEmpty else { return }
        let active = shelf.active
        for (idx, title, r) in tabs {
            let on = idx == active
            let hot = spot == .shelfTab(idx)
            if on || hot {
                ink(1).withAlphaComponent(on ? (dark ? 0.13 : 0.09) : (dark ? 0.06 : 0.04)).setFill()
                NSBezierPath(roundedRect: r, xRadius: r.height / 2, yRadius: r.height / 2).fill()
            }
            draw(title, at: NSRect(x: r.minX, y: r.minY + 3.5, width: r.width, height: 15), size: 12, weight: on ? .semibold : .medium, color: ink(on || hot ? 1 : 2), align: .center)
        }
    }

    /// Home bottom strip: focused cover's full untruncated name on the left, compact shortcuts on the right.
    private func drawHomeFooter(_ l: Launcher) {
        drawHairline(y: footTop)
        let mid = footTop + footH / 2
        var x = width - 18
        x = drawKey("⌘/", "keys", right: x, midY: mid, highlight: spot == .helpToggle) - 11
        x = drawKey("⌥⏎", "open", right: x, midY: mid) - 11
        x = drawKey("⌘⏎", "queue", right: x, midY: mid) - 11
        x = drawKey("⏎", "play", right: x, midY: mid) - 14

        let i = hoverRow(spot) ?? l.picked
        guard l.results.indices.contains(i) else { return }
        let h = l.results[i]
        let left: CGFloat = 22
        let w = x - left
        guard w > 40 else { return }
        draw(h.name, at: NSRect(x: left, y: footTop + 7, width: w, height: 16), size: 12.5, weight: .semibold, color: ink(1))
        let kind = h.kind.lowercased()
        let detail = h.by.isEmpty ? kind : "\(kind) · \(h.by)"
        draw(detail, at: NSRect(x: left, y: footTop + 24, width: w, height: 14), size: 11, weight: .regular, color: ink(2))
    }

    /// Compact top banner inside an album, playlist, artist, song, Up Next, or ⌘P view.
    private func drawBanner(_ l: Launcher, _ h: Hit) {
        drawHairline(y: barH + bannerH)
        let textX: CGFloat = h.isQueue ? 22 : 78
        let hasPlayBtn = l.adding == nil && !h.isQueue && !h.isTrack
        let rightLimit = hasPlayBtn ? bannerPlayRect.minX - 12 : width - 22
        let w = rightLimit - textX

        if h.isQueue {
            draw("up next", at: NSRect(x: textX, y: barH + 9, width: w, height: 20), size: 15.5, weight: .bold, color: ink(1))
            let queuedCount = l.listed.filter { $0.section == "Queued" }.count
            let sub = queuedCount > 0 ? "\(queuedCount) queued · ⏎ jump · ⌥↑↓ reorder · ⌘⌫ remove" : "⏎ jump to song · esc back"
            draw(sub, at: NSRect(x: textX, y: barH + 31, width: w, height: 15), size: 11.5, weight: .regular, color: ink(2))
            return
        }

        draw(h.name, at: NSRect(x: textX, y: barH + 9, width: w, height: 20), size: 15.5, weight: .semibold, color: ink(1))
        var parts: [String] = []
        if l.adding != nil {
            parts.append("space or ⏎ toggles playlist · esc done")
        } else {
            let by = h.by.isEmpty && h.uri.hasPrefix("spotify:album:") && l.inside != nil ? (l.listed.first?.sub ?? "") : h.by
            if h.isTrack {
                parts.append(by.isEmpty ? "song" : by)
            } else {
                let kind = h.kind.lowercased()
                parts.append(by.isEmpty ? kind : "\(kind) · \(by)")
            }
            if !h.year.isEmpty { parts.append(h.year) }
            let songs = (l.inside != nil && (h.list || h.kind == "Radio")) ? l.listed.filter { $0.ms > 0 } : []
            if !songs.isEmpty {
                let mins = (songs.reduce(0) { $0 + $1.ms } + 30000) / 60000
                let dur = mins >= 60 ? "\(mins / 60) hr \(mins % 60) min" : "\(mins) min"
                parts.append("\(songs.count) song\(songs.count == 1 ? "" : "s"), \(dur)")
            }
        }
        draw(parts.joined(separator: " · "), at: NSRect(x: textX, y: barH + 31, width: w, height: 15), size: 11.5, weight: .regular, color: ink(2))

        if hasPlayBtn {
            let r = bannerPlayRect
            let pill = NSBezierPath(roundedRect: r, xRadius: r.height / 2, yRadius: r.height / 2)
            accent.withAlphaComponent(spot == .bannerPlay ? 1.0 : 0.88).setFill()
            pill.fill()
            let fg: NSColor = dark ? NSColor(white: 0.06, alpha: 1) : .white
            drawCentered(symbol("play.fill", 10, .bold, fg), at: NSPoint(x: r.minX + 18, y: r.midY))
            draw("play", at: NSRect(x: r.minX + 27, y: r.midY - 7.5, width: r.width - 31, height: 15), size: 12, weight: .semibold, color: fg)
        }
    }

    @discardableResult
    private func drawKey(_ k: String, _ what: String, right: CGFloat, midY: CGFloat, highlight: Bool = false) -> CGFloat {
        let word = NSFont.systemFont(ofSize: 11.5, weight: .regular)
        let w = ceil((what as NSString).size(withAttributes: [.font: word]).width)
        draw(what, at: NSRect(x: right - w, y: midY - 7.5, width: w + 2, height: 15), size: 11.5, weight: .regular, color: ink(highlight ? 1 : 2))
        return drawCap(k, right: right - w - 5, midY: midY)
    }

    @discardableResult
    private func drawCap(_ k: String, right: CGFloat, midY: CGFloat) -> CGFloat {
        let w = capWidth(k), cap = NSRect(x: right - w, y: midY - 9, width: w, height: 18)
        ink(1).withAlphaComponent(0.11).setFill()
        NSBezierPath(roundedRect: cap, xRadius: 5, yRadius: 5).fill()
        draw(k, at: NSRect(x: cap.minX, y: cap.minY + 2, width: cap.width, height: 14), size: 10.5, weight: .medium, color: ink(1), align: .center)
        return cap.minX
    }

    private func capWidth(_ k: String) -> CGFloat {
        max(ceil((k as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 10.5, weight: .medium)]).width) + 9, 20)
    }

    private func drawRows(_ l: Launcher) {
        let rects = rowRects()
        let visRank = Dictionary(uniqueKeysWithValues: rects.map(\.0).sorted().enumerated().map { ($0.element, $0.offset) })
        for (i, titled, r) in rects {
            let visIdx = visRank[i] ?? 99
            let h = l.results[i]
            let compact = r.width < 340
            if titled {
                let sec = h.section.hasPrefix("Next from ") ? "next from " + h.section.dropFirst("Next from ".count) : h.section.lowercased()
                draw(sec, at: NSRect(x: listX + 8, y: r.minY - headH + 4, width: width - 2 * listX - 16, height: 15), size: 11, weight: .semibold, color: ink(2))
            }
            let on = i == l.picked, hot = i == hoverRow(spot)
            let t = thumbRect(r)
            if numbered {
                draw(h.number > 0 ? "\(h.number)" : "", at: t.offsetBy(dx: 0, dy: 6.5), size: 12, weight: .medium, color: ink(on ? 1 : 3), align: .center, mono: true)
            } else {
                drawThumb(l.covers.image(h.art, .row), in: t, round: h.round)
                if hot && l.adding == nil {
                    let rad = h.round ? t.width / 2 : 5
                    NSColor.black.withAlphaComponent(spot == .cover(i) ? 0.68 : 0.42).setFill()
                    NSBezierPath(roundedRect: t, xRadius: rad, yRadius: rad).fill()
                    drawCentered(symbol("play.fill", 11, .bold, .white), at: NSPoint(x: t.midX + 1, y: t.midY))
                }
            }
            var right = r.maxX - (compact ? 8 : 12)
            if let a = l.adding {
                if a.has?.contains(h.uri) ?? false {
                    drawCentered(symbol("checkmark.circle.fill", 14.5, .semibold, dark ? .black : .white, accent), at: NSPoint(x: right - 7, y: r.midY))
                } else {
                    drawCentered(symbol("circle", 14.5, .regular, ink(3)), at: NSPoint(x: right - 7, y: r.midY))
                }
                right -= compact ? 22 : 26
            } else if compact {
                let showChev = (on || hot) && h.opens
                if showChev {
                    drawCentered(symbol("chevron.right", 10, .semibold, ink(spot == .open(i) ? 1 : 2)), at: NSPoint(x: right - 4, y: r.midY))
                    right -= 13
                } else if visIdx < 9 {
                    draw("⌘\(visIdx + 1)", at: NSRect(x: right - 22, y: r.midY - 6.5, width: 22, height: 13), size: 10, weight: .medium, color: ink(on ? 2 : 3), align: .right, mono: true)
                    right -= 25
                }
            } else {
                if (on || hot) && h.opens {
                    drawCentered(symbol("chevron.right", 11, .semibold, ink(spot == .open(i) ? 1 : 2)), at: NSPoint(x: right - 4, y: r.midY))
                }
                right -= 18
                if visIdx < 9 {
                    draw("⌘\(visIdx + 1)", at: NSRect(x: right - 26, y: r.midY - 7, width: 24, height: 14), size: 10.5, weight: .medium, color: ink(on ? 2 : 3), align: .right, mono: true)
                    right -= 30
                }
            }
            if h.song {
                if h.liked {
                    drawCentered(symbol("heart.fill", compact ? 9.5 : 10.5, .semibold, accent), at: NSPoint(x: right - 6, y: r.midY))
                    right -= compact ? 16 : 20
                } else if !compact {
                    right -= 20
                }
            }
            if h.ms > 0 {
                let w: CGFloat = compact ? 34 : 44
                draw(mmss(h.ms), at: NSRect(x: right - w, y: r.midY - 7.5, width: w, height: 15), size: compact ? 11 : 12, weight: .regular, color: ink(2), align: .right, mono: true)
                right -= compact ? 38 : 52
            } else if !h.year.isEmpty {
                let w: CGFloat = compact ? 34 : 44
                draw(h.year, at: NSRect(x: right - w, y: r.midY - 7.5, width: w, height: 15), size: compact ? 11 : 12, weight: .regular, color: ink(2), align: .right, mono: true)
                right -= compact ? 38 : 52
            }
            let x = t.maxX + (compact ? 9 : 12)
            var nameW = right - x
            if h.explicit { nameW -= 16 }
            let rawSub = (numbered && h.sub == l.listed.first?.sub) || l.adding != nil ? "" : h.sub
            let sub = lowerKindPrefix(rawSub)
            let titleSize: CGFloat = compact ? 12.5 : 13.5
            let subSize: CGFloat = compact ? 11 : 11.5
            let used = draw(h.name, at: NSRect(x: x, y: sub.isEmpty ? r.midY - 8.5 : r.minY + 3, width: nameW, height: 17), size: titleSize, weight: .medium, color: ink(1))
            if h.explicit { drawChip(at: NSPoint(x: x + used + 5, y: sub.isEmpty ? r.midY - 6 : r.minY + 5.5)) }
            draw(sub, at: NSRect(x: x, y: r.minY + 19.5, width: right - x, height: 14), size: subSize, weight: .regular, color: ink(2))
        }
        if l.busy && rects.isEmpty {
            draw("searching…", at: NSRect(x: 24, y: listTop + 14, width: width - 48, height: 20), size: 13.5, weight: .regular, color: ink(2))
        }
    }

    private func lowerKindPrefix(_ s: String) -> String {
        for p in ["Song · ", "Album · ", "Single · ", "Compilation · ", "Playlist · ", "Podcast · ", "Episode · "] where s.hasPrefix(p) {
            return p.lowercased() + s.dropFirst(p.count)
        }
        if ["Song", "Album", "Single", "Compilation", "Playlist", "Artist", "Radio", "Podcast", "Episode"].contains(s) {
            return s.lowercased()
        }
        return s
    }

    private func drawNote(_ l: Launcher, _ n: String) {
        let (name, say) = switch n {
        case "no results": ("magnifyingglass", "nothing on spotify by that name")
        case "no songs": ("music.note.list", "no songs in here yet")
        case "no songs match": ("music.note.list", "none of these match")
        case "no playlist matches": ("music.note.list", "you have no playlist by that name")
        case "queue empty": ("list.bullet", "nothing queued up next")
        case "starting spot…": ("play.circle", "starting spot…")
        default: ("exclamationmark.triangle", n.lowercased())
        }
        if l.home {
            guard l.results.isEmpty else { return }
            wrapped(say, at: NSRect(x: 60, y: (shelfTop + footTop) / 2 - 9, width: width - 120, height: 40), size: 13.5, color: ink(2), align: .center)
        } else if let last = rowRects().last {
            wrapped(say, at: NSRect(x: listX + 12, y: last.2.maxY + 10, width: width - 2 * listX - 24, height: 40), size: 13, color: ink(2))
        } else {
            let mid = NSPoint(x: width / 2, y: (listTop + footTop) / 2)
            drawCentered(symbol(name, 26, .regular, ink(3)), at: NSPoint(x: mid.x, y: mid.y - 24))
            wrapped(say, at: NSRect(x: 60, y: mid.y + 2, width: width - 120, height: 48), size: 13.5, color: ink(2), align: .center)
        }
    }

    private func drawFoot(_ l: Launcher) {
        guard let n = l.now else {
            drawHairline(y: footTop)
            let mid = footTop + footH / 2
            var x = width - 18
            x = drawKey("⌘/", "keys", right: x, midY: mid) - 11
            x = drawKey("⌘⏎", "queue", right: x, midY: mid) - 11
            _ = drawKey("⏎", "play", right: x, midY: mid)
            return
        }
        let x: CGFloat = 56, right = buttons.last!.0.minX - 10
        draw(n.name, at: NSRect(x: x, y: footTop + 7, width: right - x, height: 16), size: 12.5, weight: .semibold, color: ink(1))
        draw(n.artists, at: NSRect(x: x, y: footTop + 24, width: right - x, height: 14), size: 11, weight: .regular, color: ink(spot == .now ? 1 : 2))
    }

    /// `⌘/`: clean 2-column keyboard reference right inside the card.
    private func drawHelp() {
        draw("keyboard shortcuts", at: NSRect(x: 20, y: barH + 10, width: 260, height: 20), size: 14.5, weight: .bold, color: ink(1))
        draw("esc or ⌘/ to close", at: NSRect(x: width - 160, y: barH + 12, width: 140, height: 15), size: 11, weight: .regular, color: ink(2), align: .right)

        let leftCol: [(String, String)] = [
            ("⏎ / ⌘1–9", "play immediately"),
            ("⇧⏎ / ⌘⏎", "play next / add to queue"),
            ("⌥⏎ / →", "open album, playlist, or artist"),
            ("← / ⌘[ / esc", "go back"),
            ("⌘⌫", "go home (or remove in up next)"),
            ("⌥↑ / ⌥↓", "reorder queued song in up next"),
            ("← → / tab", "browse covers / switch shelf"),
            ("pageup / dn", "jump 5 covers or a page"),
            ("@ # a: p: s:", "filter search (or paste link)"),
        ]
        let rightCol: [(String, String)] = [
            ("space", "play / pause (or toggle in ⌘p)"),
            ("⌘← / ⌘→", "previous / next song"),
            ("⌥⌘← / ⌥⌘→", "seek −10s / +10s"),
            ("⌘− / ⌘+", "volume down / up"),
            ("⌥⌘s / ⌥⌘r", "toggle shuffle / cycle repeat"),
            ("⌘l", "like / unlike song"),
            ("⌘p", "add to playlists"),
            ("⌘r / ⌘o", "song radio / open now playing"),
            ("⌘u / ⌘c", "up next queue / copy link"),
        ]
        func drawCol(_ items: [(String, String)], x: CGFloat, colW: CGFloat) {
            var y = barH + 36
            for (k, desc) in items {
                drawCap(k, right: x + 82, midY: y + 9.5)
                draw(desc, at: NSRect(x: x + 90, y: y + 2.5, width: colW - 90, height: 15), size: 11.5, weight: .regular, color: ink(1))
                y += 22
            }
        }
        drawCol(leftCol, x: 20, colW: 264)
        drawCol(rightCol, x: 296, colW: 264)
        drawHairline(y: footTop)
        draw("⌘w hide · ⌘q quit launcher", at: NSRect(x: 20, y: footTop + 15, width: width - 40, height: 15), size: 11.5, weight: .regular, color: ink(2), align: .center)
    }

    private func drawThumb(_ img: CGImage?, in r: NSRect, round: Bool) {
        let rad = round ? r.width / 2 : 5
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(roundedRect: r, xRadius: rad, yRadius: rad).addClip()
        if let img {
            NSImage(cgImage: img, size: r.size).draw(in: r, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        } else {
            ink(1).withAlphaComponent(0.10).setFill()
            r.fill()
            drawCentered(symbol("music.note", 13, .regular, ink(3)), at: NSPoint(x: r.midX, y: r.midY))
        }
        NSGraphicsContext.restoreGraphicsState()
    }

    private func drawChip(at p: NSPoint) {
        let r = NSRect(x: p.x, y: p.y, width: 12, height: 12)
        ink(3).setFill()
        NSBezierPath(roundedRect: r, xRadius: 2.5, yRadius: 2.5).fill()
        draw("E", at: r.offsetBy(dx: 0, dy: 0.5), size: 8.5, weight: .bold, color: dark ? .black : .white, align: .center)
    }

    @discardableResult
    private func draw(_ s: String, at r: NSRect, size: CGFloat, weight: NSFont.Weight, color: NSColor, align: NSTextAlignment = .left, mono: Bool = false) -> CGFloat {
        guard r.width > 0 else { return 0 }
        let para = NSMutableParagraphStyle()
        para.lineBreakMode = .byTruncatingTail
        para.alignment = align
        let font = mono ? NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight) : NSFont.systemFont(ofSize: size, weight: weight)
        let a = NSAttributedString(string: s, attributes: [.font: font, .foregroundColor: color, .paragraphStyle: para])
        a.draw(with: r, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        return min(a.size().width, r.width)
    }

    private func wrapped(_ s: String, at r: NSRect, size: CGFloat, color: NSColor, align: NSTextAlignment = .left) {
        let para = NSMutableParagraphStyle()
        para.alignment = align
        NSAttributedString(string: s, attributes: [.font: NSFont.systemFont(ofSize: size), .foregroundColor: color, .paragraphStyle: para])
            .draw(with: r, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    private func drawCentered(_ img: NSImage?, at c: NSPoint) {
        guard let img else { return }
        img.draw(in: NSRect(x: c.x - img.size.width / 2, y: c.y - img.size.height / 2, width: img.size.width, height: img.size.height))
    }

    private func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ colors: NSColor...) -> NSImage? {
        let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: weight).applying(.init(paletteColors: colors))
        return NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(cfg)
    }
}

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
