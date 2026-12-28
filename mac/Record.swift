// What moves: drifting cover-tinted ambient orbs, cover artwork, the single clean cover shelf,
// and the progress bar. All of it is Core Animation on small layers of its own, never a view
// redrawn: redrawing the card twice a second once held ~100 MB of window server buffers.

import AppKit

// MARK: motion

@MainActor
var still: Bool { Demo.still || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

/// Move a layer's property to `to` on a spring, from wherever it is on screen now (so a key held
/// down never makes it jump). Already going there: left alone.
@MainActor
func glide(_ l: CALayer, _ key: String, _ to: NSObject, animated: Bool = true, stiffness: CGFloat = 340, damping: CGFloat = 30) {
    if let had = l.value(forKeyPath: key) as? NSObject, had.isEqual(to) { return }
    let from = (l.presentation() ?? l).value(forKeyPath: key)
    l.setValue(to, forKeyPath: key)
    guard animated, !still else { return l.removeAnimation(forKey: key) }
    let a = CASpringAnimation(keyPath: key)
    (a.mass, a.stiffness, a.damping) = (1, stiffness, damping)
    (a.fromValue, a.toValue) = (from, to)
    a.duration = a.settlingDuration
    l.add(a, forKey: key)
}

/// Fade a layer's opacity (or color, or picture) over: this is all that's left under Reduce Motion.
@MainActor
func ease(_ l: CALayer, _ key: String, _ to: Any?, _ secs: CFTimeInterval) {
    let from = (l.presentation() ?? l).value(forKeyPath: key) ?? l.value(forKeyPath: key)
    l.setValue(to, forKeyPath: key)
    guard secs > 0, from != nil, to != nil else { return l.removeAnimation(forKey: key) }
    let a = CABasicAnimation(keyPath: key)
    (a.fromValue, a.toValue, a.duration) = (from, to, secs)
    a.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
    l.add(a, forKey: key)
}

func boxed(_ p: CGPoint) -> NSObject { NSValue(point: p) }
func boxed(_ t: CATransform3D) -> NSObject { NSValue(caTransform3D: t) }

/// A view that only holds layers: its own, top left first, clicks going through to the card.
final class LayerView: NSView {
    let base = CALayer()
    override init(frame: NSRect) {
        super.init(frame: frame)
        layer = CALayer()
        wantsLayer = true
        // (one down: AppKit turns the view's own layer back the right way up)
        base.isGeometryFlipped = true
        layer?.addSublayer(base)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func setFrameSize(_ s: NSSize) {
        super.setFrameSize(s)
        base.frame = bounds
    }
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
}

// MARK: ambient light

/// Three oversized, soft cover-colored radial orbs that bathe the glass evenly and drift very
/// slowly along non-repeating paths, gently accelerating and breathing with the music's smoothed
/// energy. Pure Core Animation on GPU layers, zero view redraws, resting centered when paused or
/// under Reduce Motion.
@MainActor
final class AmbientLight {
    let root = CALayer()
    private let orbs: [CAGradientLayer]
    private var lastLight: Light?
    private var lastDark: Bool?

    private var phase: Double = 0
    private var flow: Double = 0
    private var bass: Double = 0
    private var mid: Double = 0
    private var high: Double = 0
    private var lastTick: CFTimeInterval = 0
    private var tickCount = 0
    private var settled = true
    private var baseAlphas: [Float] = [0.60, 0.50, 0.44]

    private static let sizes: [CGSize] = [
        CGSize(width: 360, height: 300),
        CGSize(width: 320, height: 270),
        CGSize(width: 300, height: 260),
    ]
    private static let stops: [CGFloat] = [1.0, 0.72, 0.40, 0.16, 0.04, 0.0]
    private static let locations: [NSNumber] = [0, 0.24, 0.48, 0.70, 0.88, 1]

    init(frame: CGRect) {
        root.frame = frame
        root.masksToBounds = true
        root.opacity = 0
        orbs = AmbientLight.sizes.map { sz in
            let g = CAGradientLayer()
            g.type = .radial
            (g.startPoint, g.endPoint) = (CGPoint(x: 0.5, y: 0.5), CGPoint(x: 1, y: 1))
            g.bounds = CGRect(origin: .zero, size: sz)
            g.locations = AmbientLight.locations
            g.contentsScale = 1
            return g
        }
        orbs.forEach(root.addSublayer)
        applyPose(duration: 0)
    }

    func set(_ light: Light?, dark: Bool, animated: Bool, slow: Bool) {
        guard light !== lastLight || dark != lastDark else { return }
        let wasNil = lastLight == nil
        lastLight = light
        lastDark = dark
        guard let light else {
            if animated { ease(root, "opacity", Float(0), 0.35) } else { root.opacity = 0 }
            return
        }
        let colors = dark ? light.darkOrbs : light.brightOrbs
        let scale: Float = light.gray ? (dark ? 0.36 : 0.34) : 1.0
        let peaks: [Float] = dark ? [0.62, 0.52, 0.44] : [0.52, 0.44, 0.36]
        baseAlphas = peaks.map { $0 * scale }

        let fade = animated && !wasNil ? (slow ? 0.85 : 0.35) : 0
        for (i, orb) in orbs.enumerated() {
            let c = colors[i % colors.count]
            let grad = AmbientLight.stops.map { c.withAlphaComponent($0).cgColor }
            if fade > 0 {
                ease(orb, "colors", grad, fade)
                ease(orb, "opacity", baseAlphas[i], fade)
            } else {
                orb.removeAnimation(forKey: "colors")
                orb.colors = grad
                orb.opacity = baseAlphas[i]
            }
        }
        if wasNil {
            if animated { ease(root, "opacity", Float(1), 0.35) } else { root.opacity = 1 }
        } else if root.opacity != 1 {
            if animated { ease(root, "opacity", Float(1), 0.25) } else { root.opacity = 1 }
        }
    }

    /// 20 Hz audio stream (16 bands + beat): integrate heavily smoothed energy into slow orbital
    /// motion and gentle breathing, committing Core Animation updates at ~10 Hz.
    func hear(_ l: [Int]) {
        guard !still, lastLight != nil else { return }
        let now = CACurrentMediaTime()
        let dt = lastTick == 0 ? 0.05 : min(max(now - lastTick, 0.01), 0.12)
        lastTick = now

        let silent = !l.contains { $0 > 0 }
        let bRaw = bandAvg(l, 0..<4)
        let mRaw = bandAvg(l, 4..<11)
        let hRaw = bandAvg(l, 11..<16)

        func smooth(_ cur: Double, _ target: Double) -> Double {
            cur + (target - cur) * (target > cur ? 0.12 : 0.045)
        }
        bass = smooth(bass, silent ? 0 : bRaw)
        mid = smooth(mid, silent ? 0 : mRaw)
        high = smooth(high, silent ? 0 : hRaw)

        let energy = 0.45 * bass + 0.35 * mid + 0.20 * high
        let targetFlow = silent ? 0.0 : (0.11 + energy * 0.26)
        flow += (targetFlow - flow) * (targetFlow > flow ? 0.09 : 0.05)

        if silent && flow < 0.002 && bass < 0.004 && mid < 0.004 && high < 0.004 {
            if !settled {
                settled = true
                (flow, bass, mid, high) = (0, 0, 0, 0)
                applyPose(duration: 0.35)
            }
            return
        }
        settled = false
        phase += dt * flow
        tickCount += 1
        if tickCount % 2 == 0 { applyPose(duration: 0.12) }
    }

    func halt() {
        lastTick = 0
        tickCount = 0
        (flow, bass, mid, high) = (0, 0, 0, 0)
        settled = true
        orbs.forEach {
            $0.removeAnimation(forKey: "position")
            $0.removeAnimation(forKey: "transform")
        }
        applyPose(duration: 0)
    }

    private func bandAvg(_ l: [Int], _ r: Range<Int>) -> Double {
        guard l.count >= r.upperBound else { return 0 }
        let sum = r.reduce(0) { $0 + min(max(l[$1], 0), 99) }
        return Double(sum) / Double(r.count * 99)
    }

    /// Position, gentle rotation, and subtle scale/opacity breathing for each orb. At `phase == 0`
    /// the three orbs sit in a balanced, centered resting composition across the card.
    private func applyPose(duration: CFTimeInterval) {
        let w = Double(root.bounds.width), h = Double(root.bounds.height)
        let p = phase
        let coords: [(Double, Double, Double, Double)] = [
            // (nx, ny, band, rot)
            (0.50 + 0.22 * sin(p) + 0.06 * sin(p * 0.43), 0.44 + 0.18 * sin(p * 0.77), bass, p * 0.16),
            (0.52 + 0.24 * cos(p * 0.83), 0.50 - 0.20 * cos(p * 1.13), mid, -p * 0.14 + 0.45),
            (0.48 - 0.20 * cos(p * 0.67), 0.54 + 0.18 * cos(p * 0.91), high, p * 0.12 - 0.35),
        ]
        CATransaction.begin()
        CATransaction.setDisableActions(duration == 0)
        if duration > 0 {
            CATransaction.setAnimationDuration(duration)
            CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .linear))
        }
        for (i, orb) in orbs.enumerated() {
            let (nx, ny, band, rot) = coords[i]
            orb.position = CGPoint(x: nx * w, y: ny * h)
            let s = CGFloat(1.0 + 0.13 * band)
            var t = CATransform3DMakeRotation(CGFloat(rot), 0, 0, 1)
            t = CATransform3DScale(t, s, s, 1)
            orb.transform = t
            orb.opacity = min(1, baseAlphas[i] + Float(0.07 * band))
        }
        CATransaction.commit()
    }
}

// MARK: artwork

/// Clean square cover art (or circular artist portrait) with a subtle cover-tinted rim bloom.
/// Scales smoothly between hero, banner, and footer sizes.
@MainActor
final class Artwork {
    static let side: CGFloat = 84
    let root = CALayer()
    private let halo = CAGradientLayer()
    private let shade = CALayer()
    private let face = CALayer()
    private var shown: String?
    private var corner: CGFloat = 9
    private var round = false

    init() {
        let s = Artwork.side
        root.anchorPoint = .zero
        root.bounds = CGRect(x: 0, y: 0, width: s, height: s)

        halo.type = .radial
        (halo.startPoint, halo.endPoint) = (CGPoint(x: 0.5, y: 0.5), CGPoint(x: 1, y: 1))
        halo.frame = CGRect(x: -24, y: -24, width: s + 48, height: s + 48)
        halo.opacity = 0.5
        root.addSublayer(halo)

        shade.frame = root.bounds
        (shade.shadowOpacity, shade.shadowRadius, shade.shadowOffset) = (0.36, 9, CGSize(width: 0, height: 4))
        root.addSublayer(shade)

        face.frame = root.bounds
        face.masksToBounds = true
        face.contentsGravity = .resizeAspectFill
        face.borderWidth = 1
        face.borderColor = CGColor(gray: 1, alpha: 0.14)
        root.addSublayer(face)
    }

    func place(_ r: CGRect, animated: Bool) {
        let k = r.width / Artwork.side
        glide(root, "position", boxed(r.origin), animated: animated, stiffness: 320, damping: 30)
        glide(root, "transform", boxed(CATransform3DMakeScale(k, k, 1)), animated: animated, stiffness: 320, damping: 30)
        // keep a crisp ~9pt visual radius at hero, ~7pt at banner, ~6pt at mini
        let targetCorner: CGFloat = r.width >= 70 ? 9 : r.width >= 38 ? 7 : 6
        corner = targetCorner / max(k, 0.25)
        face.borderWidth = 1 / max(k, 0.35)
    }

    func show(_ id: String, _ img: CGImage?, blank: CGImage, round: Bool, dark: Bool, animated: Bool) {
        self.round = round
        let r = round ? Artwork.side / 2 : corner
        if abs(face.cornerRadius - r) > 0.2 || shade.shadowPath == nil {
            ease(face, "cornerRadius", r, animated ? 0.24 : 0)
            shade.shadowPath = CGPath(roundedRect: root.bounds, cornerWidth: r, cornerHeight: r, transform: nil)
        }
        face.borderColor = CGColor(gray: dark ? 1 : 0, alpha: dark ? 0.15 : 0.10)
        let picture = img ?? blank
        guard id != shown || (face.contents as! CGImage?) !== picture else { return }
        shown = id
        ease(face, "contents", picture, animated ? 0.20 : 0)
    }

    func tint(_ c: NSColor, halo strength: CGFloat) {
        halo.colors = [1, 0.5, 0.16, 0].map { c.withAlphaComponent(strength * $0).cgColor }
        halo.locations = [0, 0.35, 0.7, 1]
    }

    func calm() {
        halo.opacity = 0.5
    }
}

// MARK: single clean cover shelf

/// One clean horizontal strip of pure square cover tiles (no cramped captions underneath; the
/// footer shows the focused item's full title). Tabs above flip between Recent and Playlists.
@MainActor
final class Shelf {
    nonisolated static let side: CGFloat = 78
    static let gap: CGFloat = 12
    static let pitch: CGFloat = side + gap
    static let lead: CGFloat = 18  // left inset of the first cover

    let root = CALayer()
    private let rail = CALayer()
    private let strip = CALayer()
    private var slots: [String: Slot] = [:]
    private var offs: [CGFloat] = [0, 0]
    private var rows: [Range<Int>] = []
    private var picked = 0
    private var shownShelf = -1
    private let w: CGFloat

    private final class Slot {
        let box = CALayer()
        let face = CALayer()
        let ring = CALayer()
        let badge = CALayer()

        init() {
            let s = Shelf.side
            let b = CGRect(x: 0, y: 0, width: s, height: s)
            box.bounds = b
            box.anchorPoint = CGPoint(x: 0.5, y: 0.5)

            face.frame = b
            face.masksToBounds = true
            face.contentsGravity = .resizeAspectFill
            face.borderWidth = 0.5
            (face.shadowOpacity, face.shadowRadius, face.shadowOffset) = (0, 0, .zero)
            box.addSublayer(face)

            ring.frame = b.insetBy(dx: -2.5, dy: -2.5)
            ring.borderWidth = 2
            ring.backgroundColor = nil
            ring.opacity = 0
            box.addSublayer(ring)
        }
    }

    init(width: CGFloat) {
        w = width
        root.frame = CGRect(x: 0, y: 0, width: width, height: height - 2 * margin)
        rail.frame = root.bounds
        // soft fade only at the far right edge where the strip continues off-screen
        let m = CAGradientLayer()
        m.frame = CGRect(x: 0, y: shelfTop, width: width, height: footTop - shelfTop)
        (m.startPoint, m.endPoint) = (CGPoint(x: 0, y: 0.5), CGPoint(x: 1, y: 0.5))
        m.colors = [0, 1, 1, 0.06].map { CGColor(gray: 0, alpha: $0) }
        m.locations = [0, 0.015, 0.91, 1]
        rail.mask = m
        strip.anchorPoint = .zero
        strip.bounds = root.bounds
        rail.addSublayer(strip)
        root.addSublayer(rail)
    }

    var offset: CGFloat { rows.indices.contains(active) ? offs[active] : 0 }
    var hasScrollAnimation: Bool { strip.animation(forKey: "position.x") != nil }

    /// Top Y of the single cover row.
    func coverTop(_ s: Int = 0) -> CGFloat { shelfTop + 40 }

    /// Center Y of the cover square.
    func centerY(_ s: Int = 0) -> CGFloat { coverTop(s) + Shelf.side / 2 }

    /// Left X of tile `i` on shelf `s`.
    private func tileX(_ i: Int, _ s: Int) -> CGFloat {
        Shelf.lead + CGFloat(i) * Shelf.pitch - offs[s]
    }

    var active: Int { rows.firstIndex { $0.contains(picked) } ?? 0 }

    private func most(_ s: Int) -> CGFloat {
        guard rows.indices.contains(s) else { return 0 }
        return max(0, Shelf.lead + CGFloat(rows[s].count) * Shelf.pitch - Shelf.gap + Shelf.lead - w)
    }

    func set(_ hits: [Hit], shelves: [Range<Int>], picked: Int, moved: Bool, hover: Int?, badge: Bool, covers: Covers, ink1: NSColor, accent: NSColor, blank: CGImage, animated: Bool, scrollAnimated: Bool? = nil) {
        rows = shelves
        self.picked = picked
        guard !shelves.isEmpty else {
            slots.values.forEach { $0.box.removeFromSuperlayer() }
            slots = [:]
            shownShelf = -1
            strip.removeAnimation(forKey: "position.x")
            strip.position = .zero
            return
        }
        let s = active
        while offs.count < shelves.count { offs.append(0) }
        let switched = shownShelf != -1 && shownShelf != s
        shownShelf = s

        if moved {
            let idx = picked - shelves[s].lowerBound
            let left = Shelf.lead + CGFloat(idx) * Shelf.pitch
            let right = left + Shelf.side
            if left - offs[s] < Shelf.lead {
                offs[s] = left - Shelf.lead
            } else if right - offs[s] > w - 34 {
                offs[s] = right - (w - 34)
            }
        }
        offs[s] = max(0, min(offs[s], most(s)))

        let animateScroll = (scrollAnimated ?? animated) && animated && !switched && !still
        let curOff: CGFloat = animateScroll ? -(strip.presentation()?.position.x ?? strip.position.x) : offs[s]
        let loOff = min(curOff, offs[s])
        let hiOff = max(curOff, offs[s])

        if animateScroll {
            glide(strip, "position.x", NSNumber(value: Double(-offs[s])), animated: true, stiffness: 440, damping: 34)
        } else {
            strip.removeAnimation(forKey: "position.x")
            strip.position.x = -offs[s]
        }

        var live = Set<String>()
        for i in 0..<shelves[s].count {
            let sx = Shelf.lead + CGFloat(i) * Shelf.pitch
            guard sx + Shelf.side > loOff - Shelf.pitch, sx < hiOff + w + Shelf.pitch else { continue }
            let n = shelves[s].lowerBound + i, h = hits[n]
            let baseId = "\(s) \(h.uri)"
            let id = live.contains(baseId) ? "\(baseId) #\(i)" : baseId
            live.insert(id)
            let fresh = slots[id] == nil
            let slot = slots[id] ?? Slot()
            if fresh {
                slots[id] = slot
                strip.addSublayer(slot.box)
            }
            let on = n == picked, hot = n == hover
            let r = h.round ? Shelf.side / 2 : 10
            if slot.face.cornerRadius != r || slot.box.shadowPath == nil {
                slot.face.cornerRadius = r
                slot.ring.cornerRadius = h.round ? (Shelf.side + 5) / 2 : 12.5
                slot.box.shadowPath = CGPath(roundedRect: CGRect(x: 0, y: 0, width: Shelf.side, height: Shelf.side), cornerWidth: r, cornerHeight: r, transform: nil)
            }
            slot.face.borderColor = ink1.withAlphaComponent(on ? 0.25 : 0.12).cgColor
            let img = covers.image(h.art, .tile) ?? blank
            if (slot.face.contents as! CGImage?) !== img { ease(slot.face, "contents", img, fresh || !animated ? 0 : 0.18) }

            slot.ring.borderColor = (covers.light(h.art)?.glow ?? accent).cgColor
            let ringOp: Float = on ? 0.92 : 0
            if slot.ring.opacity != ringOp { ease(slot.ring, "opacity", ringOp, animated ? 0.14 : 0) }

            let glow = on ? covers.light(h.art)?.glow : nil
            slot.box.shadowColor = (glow ?? .black).cgColor
            (slot.box.shadowRadius, slot.box.shadowOpacity, slot.box.shadowOffset) = on
                ? (13, glow == nil ? 0.42 : 0.60, CGSize(width: 0, height: 5))
                : (6, 0.26, CGSize(width: 0, height: 3))
            slot.box.zPosition = on ? 10 : hot ? 5 : 0

            let k: CGFloat = on ? 1.06 : hot ? 1.03 : 1.0
            let cx = sx + Shelf.side / 2
            let cy = centerY(s) + (on ? -3 : 0)
            if fresh || switched || !animated || still {
                slot.box.removeAnimation(forKey: "position.x")
                slot.box.removeAnimation(forKey: "position.y")
                slot.box.removeAnimation(forKey: "transform")
                slot.box.position = CGPoint(x: cx, y: cy)
                slot.box.transform = CATransform3DMakeScale(k, k, 1)
            } else {
                glide(slot.box, "position.x", NSNumber(value: Double(cx)), animated: true, stiffness: 440, damping: 34)
                glide(slot.box, "position.y", NSNumber(value: Double(cy)), animated: true, stiffness: 440, damping: 34)
                glide(slot.box, "transform", boxed(CATransform3DMakeScale(k, k, 1)), animated: true, stiffness: 440, damping: 34)
            }
            if fresh && switched && animated && !still {
                slot.box.opacity = 1
                let f = CABasicAnimation(keyPath: "opacity")
                (f.fromValue, f.toValue, f.duration) = (0, 1, 0.16)
                slot.box.add(f, forKey: "fadeIn")
            }

            showBadge(slot, hot, lit: badge, round: h.round)
        }
        for (id, slot) in slots where !live.contains(id) {
            slot.box.removeFromSuperlayer()
            slots[id] = nil
        }
    }

    private func showBadge(_ s: Slot, _ on: Bool, lit: Bool, round: Bool) {
        if on && s.badge.superlayer == nil {
            let size: CGFloat = 26
            let rect = round
                ? CGRect(x: (Shelf.side - size) / 2, y: (Shelf.side - size) / 2, width: size, height: size)
                : CGRect(x: Shelf.side - size - 5, y: Shelf.side - size - 5, width: size, height: size)
            s.badge.frame = rect
            s.badge.contents = Shelf.playBadge
            s.face.addSublayer(s.badge)
        } else if !on && s.badge.superlayer != nil {
            s.badge.removeFromSuperlayer()
        }
        s.badge.opacity = lit ? 1.0 : 0.85
    }

    private static let playBadge: CGImage = {
        let c = bitmap(64, 64)
        c.setFillColor(CGColor(gray: 0.06, alpha: 0.82))
        c.fillEllipse(in: CGRect(x: 2, y: 2, width: 60, height: 60))
        c.setStrokeColor(CGColor(gray: 1, alpha: 0.25))
        c.setLineWidth(2)
        c.strokeEllipse(in: CGRect(x: 2, y: 2, width: 60, height: 60))
        stamp(c, "play.fill", 24, .white, at: CGPoint(x: 34, y: 32))
        return c.makeImage()!
    }()

    /// The tile under `p`, and whether `p` is on its visible play button.
    func hit(_ p: CGPoint, hits: [Hit]) -> (Int, Bool)? {
        guard rows.indices.contains(active) else { return nil }
        let s = active, top = coverTop(s)
        guard p.y >= top - 6 && p.y <= top + Shelf.side + 6 else { return nil }
        for i in 0..<rows[s].count {
            let lx = tileX(i, s)
            guard p.x >= lx - 2 && p.x <= lx + Shelf.side + 2 else { continue }
            let n = rows[s].lowerBound + i
            let round = hits.indices.contains(n) && hits[n].round
            let badgeRect = round
                ? CGRect(x: lx + (Shelf.side - 28) / 2, y: top + (Shelf.side - 28) / 2, width: 28, height: 28)
                : CGRect(x: lx + Shelf.side - 33, y: top + Shelf.side - 33, width: 32, height: 32)
            return (n, badgeRect.contains(p))
        }
        return nil
    }

    /// Where a cover stands: a detail banner opened from it springs from here.
    func frame(_ n: Int) -> CGRect? {
        guard rows.indices.contains(active), rows[active].contains(n) else { return nil }
        let s = active
        let lx = tileX(n - rows[s].lowerBound, s)
        return CGRect(x: lx, y: coverTop(s), width: Shelf.side, height: Shelf.side)
    }

    /// The tile on the other shelf aligned visually with `n`, or its start if switched fresh.
    func across(from n: Int, to s: Int) -> Int {
        guard rows.indices.contains(s) else { return n }
        return rows[s].lowerBound
    }

    /// Two fingers over the shelf slide it horizontally.
    func scroll(at p: CGPoint, by dx: CGFloat, animated: Bool = false) -> Bool {
        guard rows.indices.contains(active), p.y >= shelfTop && p.y <= footTop else { return false }
        let s = active
        let hadAnim = !animated && strip.animation(forKey: "position.x") != nil
        if hadAnim {
            if let pres = strip.presentation() {
                offs[s] = max(0, min(-pres.position.x, most(s)))
            }
            strip.removeAnimation(forKey: "position.x")
        }
        let next = max(0, min(offs[s] + dx, most(s)))
        guard next != offs[s] || hadAnim else { return false }
        offs[s] = next
        return true
    }

    func rewind() {
        offs = [0, 0]
        shownShelf = -1
        strip.removeAnimation(forKey: "position.x")
        strip.position = .zero
    }
}

// MARK: how far along

/// The song's progress: a track and a fill, which Core Animation runs to the end by itself. On the
/// home page it's in the hero, with the time under it; elsewhere it's the foot's top edge.
@MainActor
final class Progress {
    let root = CALayer()
    private let track = CALayer(), fill = CALayer(), knob = CALayer()
    private(set) var rect = CGRect.zero
    let time = Digits()

    init() {
        for l in [track, fill, knob] { root.addSublayer(l) }
        fill.anchorPoint = .zero
        knob.bounds = CGRect(x: 0, y: 0, width: 12, height: 12)
        knob.cornerRadius = 6
        (knob.shadowOpacity, knob.shadowRadius, knob.shadowOffset) = (0.3, 2, CGSize(width: 0, height: 1))
        root.addSublayer(time.root)
    }

    func color(_ c: NSColor, ink: NSColor) {
        fill.backgroundColor = c.cgColor
        track.backgroundColor = ink.withAlphaComponent(0.18).cgColor
        knob.backgroundColor = .white
    }

    /// At `r`, `at` of the way along (0–1), with `left` seconds to go (nil: standing still).
    /// `held`: the mouse is on it, so it shows a knob.
    func run(_ r: CGRect, at: CGFloat, left: Double?, held: Bool) {
        rect = r
        let round = r.height > 2 ? r.height / 2 : 0
        track.frame = r
        (track.cornerRadius, fill.cornerRadius) = (round, round)
        let x = r.width * at
        fill.removeAnimation(forKey: "run")
        knob.removeAnimation(forKey: "run")
        fill.position = r.origin
        fill.bounds = CGRect(x: 0, y: 0, width: x, height: r.height)
        knob.position = CGPoint(x: r.minX + x, y: r.midY)
        knob.isHidden = !held
        guard let left, left > 0, at < 1 else { return }
        for (l, key, from, to) in [(fill, "bounds.size.width", x, r.width), (knob, "position.x", r.minX + x, r.maxX)] {
            let a = CABasicAnimation(keyPath: key)
            (a.fromValue, a.toValue, a.duration) = (from, to, left)
            a.timingFunction = CAMediaTimingFunction(name: .linear)
            a.preferredFrameRateRange = CAFrameRateRange(minimum: 8, maximum: 30, preferred: 10)
            l.setValue(to, forKeyPath: key)
            l.add(a, forKey: "run")
        }
    }

    func halt() {
        fill.removeAnimation(forKey: "run")
        knob.removeAnimation(forKey: "run")
    }
}

/// The time so far. Digits are drawn once each and swapped as pictures, so a second going by
/// draws nothing.
@MainActor
final class Digits {
    let root = CALayer()
    private var cells: [CALayer] = []
    private var pictures: [Character: CGImage] = [:]
    private var color = NSColor.white
    private var said = ""
    static let font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .medium)

    func ink(_ c: NSColor) {
        guard c != color || pictures.isEmpty else { return }
        color = c
        pictures = [:]
        let s = said
        said = ""
        say(s)
    }

    func say(_ s: String) {
        guard s != said else { return }
        said = s
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        while cells.count < s.count {
            let l = CALayer()
            l.anchorPoint = .zero
            cells.append(l)
            root.addSublayer(l)
        }
        var x: CGFloat = 0
        for (i, l) in cells.enumerated() {
            guard i < s.count else { l.contents = nil; continue }
            let img = picture(Array(s)[i])
            l.contents = img
            l.frame = CGRect(x: x, y: 0, width: CGFloat(img.width) / 2, height: CGFloat(img.height) / 2)
            x += CGFloat(img.width) / 2
        }
    }

    private func picture(_ ch: Character) -> CGImage {
        if let i = pictures[ch] { return i }
        let a: [NSAttributedString.Key: Any] = [.font: Digits.font, .foregroundColor: color]
        let size = (String(ch) as NSString).size(withAttributes: a)
        let c = bitmap(Int((size.width * 2).rounded()), 30)
        c.scaleBy(x: 2, y: 2)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: false)
        (String(ch) as NSString).draw(at: .zero, withAttributes: a)
        NSGraphicsContext.restoreGraphicsState()
        let i = c.makeImage()!
        pictures[ch] = i
        return i
    }
}
