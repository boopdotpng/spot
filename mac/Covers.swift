// Covers, and the light they give: each one decoded once at the sizes it's shown at, and its
// palette extracted once into ambient colors that drift across the glass. Nothing runs per frame.

import AppKit
import ImageIO
import simd

/// The sizes covers are kept at, in pixels: a row's, a record's in the crate, and the big one.
enum CoverSize: Int { case row = 64, tile = 192, big = 336 }

/// A cover's light: three ambient orb colors for dark glass and for light glass, plus its accent.
final class Light {
    let darkOrbs, brightOrbs: [NSColor]
    let glow, inked: NSColor  // the color as it reads on dark, and on light
    let gray: Bool  // no color to speak of
    init(darkOrbs: [NSColor], brightOrbs: [NSColor], glow: NSColor, inked: NSColor, gray: Bool) {
        (self.darkOrbs, self.brightOrbs, self.glow, self.inked, self.gray) = (darkOrbs, brightOrbs, glow, inked, gray)
    }
}

@MainActor
final class Covers {
    private let kept = NSCache<NSString, CGImage>()
    private let lights = NSCache<NSString, Light>()
    private var loading = Set<String>()
    /// Tried and not had (no network): not asked for again until the bar next opens.
    private var missing = Set<String>()
    var arrived: () -> Void = {}

    init() { kept.totalCostLimit = 24 << 20 }

    func retry() { missing = [] }

    /// A cover if it's here; if not it's fetched, and `arrived` says when. The big one stands in
    /// as the crate's copy until its own comes.
    func image(_ url: String, _ size: CoverSize) -> CGImage? {
        guard !url.isEmpty else { return nil }
        if let i = kept.object(forKey: key(url, size)) { return i }
        fetch(url, size)
        return size == .big ? kept.object(forKey: key(url, .tile)) : nil
    }

    /// Covers come in handfuls: one word for all of a moment's.
    private var telling = false
    private func tell() {
        guard !telling else { return }
        telling = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) {
            self.telling = false
            self.arrived()
        }
    }

    /// Asked for and not had, so there'll be no light from it.
    func dark(_ url: String) -> Bool { url.isEmpty || missing.contains(key(url, .tile) as String) }

    func light(_ url: String) -> Light? {
        guard !url.isEmpty else { return nil }
        if let l = lights.object(forKey: url as NSString) { return l }
        fetch(url, .tile)
        return nil
    }

    private func key(_ url: String, _ size: CoverSize) -> NSString { "\(size.rawValue) \(url)" as NSString }

    private func fetch(_ url: String, _ size: CoverSize) {
        let k = key(url, size) as String
        guard !loading.contains(k), !missing.contains(k) else { return }
        loading.insert(k)
        Covers.bytes(url, big: size != .row) { data in
            // decoded here, off the main thread, at the size it's shown
            let img = url == "liked" ? likedCover(size.rawValue) : data.flatMap { square($0, size.rawValue) }
            // the crate's copy is the one a light is made from
            let light = size == .tile ? img.flatMap(makeLight) : nil
            onMain {
                guard let me = (NSApp.delegate as? Launcher)?.covers else { return }
                me.loading.remove(k)
                guard let img else {
                    me.missing.insert(k)
                    return me.tell()
                }
                me.kept.setObject(img, forKey: k as NSString, cost: img.bytesPerRow * img.height)
                if let light { me.lights.setObject(light, forKey: url as NSString) }
                me.tell()
            }
        }
    }

    /// The image's file: the player's own copy on disk if it has fetched it (src/art.rs), else
    /// from Spotify. `got` is called off the main thread.
    nonisolated private static func bytes(_ url: String, big: Bool, _ got: @escaping @Sendable (Data?) -> Void) {
        let u = sized(url, big: big)
        DispatchQueue.global(qos: .userInitiated).async {
            if u == "liked" { return got(nil) }
            if Demo.on, let d = Demo.cover(u) { return got(d) }
            if let d = try? Data(contentsOf: onDisk(u)), !d.isEmpty { return got(d) }
            guard !Demo.on || Demo.live, let from = URL(string: u) else { return got(nil) }
            URLSession.shared.dataTask(with: from) { data, _, _ in got(data) }.resume()
        }
    }
}

/// Where the player keeps an image: its url flattened to a file name.
func onDisk(_ url: String) -> URL {
    let rest = url.range(of: "://").map { String(url[$0.upperBound...]) } ?? url
    let name = String(rest.map { $0.isASCII && ($0.isLetter || $0.isNumber) || $0 == "." || $0 == "-" ? $0 : "_" })
    return URL(fileURLWithPath: NSHomeDirectory() + "/.cache/spot/art/" + name)
}

let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

func bitmap(_ w: Int, _ h: Int) -> CGContext {
    CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: srgb,
              bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
}

/// An image file, decoded small, its middle square.
func square(_ data: Data, _ px: Int) -> CGImage? {
    guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
          let img = CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
    let c = bitmap(px, px)
    c.interpolationQuality = .high
    let (w, h, side) = (CGFloat(img.width), CGFloat(img.height), CGFloat(px))
    let k = side / min(w, h)
    c.draw(img, in: CGRect(x: (side - w * k) / 2, y: (side - h * k) / 2, width: w * k, height: h * k))
    return c.makeImage()
}

/// Liked Songs' cover: a heart on its own dusk.
func likedCover(_ px: Int) -> CGImage? {
    let c = bitmap(px, px), s = CGFloat(px)
    let sky = [CGColor(srgbRed: 0.30, green: 0.14, blue: 0.78, alpha: 1), CGColor(srgbRed: 0.93, green: 0.42, blue: 0.62, alpha: 1)]
    c.drawLinearGradient(CGGradient(colorsSpace: srgb, colors: sky as CFArray, locations: nil)!, start: CGPoint(x: 0, y: s), end: CGPoint(x: s, y: 0), options: [])
    stamp(c, "heart.fill", s * 0.4, .white, at: CGPoint(x: s / 2, y: s / 2))
    return c.makeImage()
}

/// What stands where a cover isn't (yet).
func blankCover(dark: Bool) -> CGImage {
    let c = bitmap(192, 192)
    c.setFillColor(CGColor(gray: dark ? 0.24 : 0.80, alpha: 1))
    c.fill(CGRect(x: 0, y: 0, width: 192, height: 192))
    stamp(c, "music.note", 66, NSColor(white: dark ? 0.46 : 0.58, alpha: 1), at: CGPoint(x: 96, y: 96))
    return c.makeImage()!
}

/// An SF Symbol drawn into a bitmap, its middle at `p`.
func stamp(_ c: CGContext, _ name: String, _ size: CGFloat, _ color: NSColor, at p: CGPoint) {
    let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .semibold).applying(.init(paletteColors: [color]))
    guard let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(cfg) else { return }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: false)
    img.draw(in: NSRect(x: p.x - img.size.width / 2, y: p.y - img.size.height / 2, width: img.size.width, height: img.size.height))
    NSGraphicsContext.restoreGraphicsState()
}

// MARK: light

typealias RGB = SIMD3<Float>

func luma(_ c: RGB) -> Float { (c * RGB(0.2126, 0.7152, 0.0722)).sum() }

/// How bright it looks: WCAG's relative luminance.
func luminance(_ c: RGB) -> Float {
    func lin(_ v: Float) -> Float { v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
    return luma(RGB(lin(c.x), lin(c.y), lin(c.z)))
}

func nsColor(_ c: RGB) -> NSColor { NSColor(srgbRed: CGFloat(c.x), green: CGFloat(c.y), blue: CGFloat(c.z), alpha: 1) }

/// A color with more (or less) color in it.
func rich(_ c: RGB, _ k: Float) -> RGB { let l = luma(c); return simd_clamp(RGB(repeating: l) + (c - RGB(repeating: l)) * k, .zero, RGB(repeating: 1)) }

func makeLight(_ img: CGImage) -> Light? {
    let n = 40
    let c = bitmap(n, n)
    c.interpolationQuality = .medium
    c.draw(img, in: CGRect(x: 0, y: 0, width: n, height: n))
    guard let raw = c.data?.assumingMemoryBound(to: UInt8.self) else { return nil }
    let px = (0..<n * n).map { i in RGB(Float(raw[i * 4 + 2]), Float(raw[i * 4 + 1]), Float(raw[i * 4])) / 255 }

    // its color: the hue most of the vivid pixels share, not an average (which is always mud)
    var bins = [(RGB, Float)](repeating: (.zero, 0), count: 18)
    for p in px {
        let (hi, lo) = (p.max(), p.min())
        guard hi > 0.12, hi - lo > 0.06 else { continue }
        let s = (hi - lo) / hi
        var h: Float = hi == p.x ? (p.y - p.z) / (hi - lo) : hi == p.y ? 2 + (p.z - p.x) / (hi - lo) : 4 + (p.x - p.y) / (hi - lo)
        if h < 0 { h += 6 }
        let w = s * s * hi
        let b = min(Int(h * 3), 17)
        bins[b].0 += p * w
        bins[b].1 += w
    }
    let best = bins.indices.max { a, b in
        func score(_ i: Int) -> Float { bins[i].1 + 0.6 * (bins[(i + 1) % 18].1 + bins[(i + 17) % 18].1) }
        return score(a) < score(b)
    }!
    let gray = bins[best].1 < Float(n * n) * 0.008
    var base = gray ? RGB(repeating: 0.8) : bins[best].0 / bins[best].1
    if !gray { base /= base.max() }
    // bright enough to read on dark glass; deep enough to read on light
    var glow = base, inked = base
    while luminance(glow) < 0.40 { glow += (RGB(repeating: 1) - glow) * 0.06 }
    if !gray {
        // a pale color darkened is brown: it's made a stronger one first
        inked = rich(inked, 1 + 1.4 * inked.min())
        inked += (RGB(repeating: 0.5) - inked) * 0.10  // while pure blue and pure red shout on white
    }
    while luminance(inked) > 0.15 { inked *= 0.95 }

    // three distinct ambient colors for the drifting glass orbs: primary hue peak, plus up to two
    // separated secondary peaks (falling back to analogous neighbors when a cover is single-hue)
    let darkOrbs: [NSColor]
    let brightOrbs: [NSColor]
    if gray {
        darkOrbs = [RGB(0.42, 0.45, 0.50), RGB(0.48, 0.45, 0.43), RGB(0.38, 0.42, 0.46)].map(nsColor)
        brightOrbs = [RGB(0.76, 0.79, 0.85), RGB(0.85, 0.82, 0.78), RGB(0.74, 0.79, 0.82)].map(nsColor)
    } else {
        func score(_ i: Int) -> Float { bins[i].1 + 0.6 * (bins[(i + 1) % 18].1 + bins[(i + 17) % 18].1) }
        func binDist(_ a: Int, _ b: Int) -> Int { let d = abs(a - b); return min(d, 18 - d) }
        func norm(_ c: RGB) -> RGB { let m = c.max(); return m > 0.001 ? c / m : RGB(repeating: 0.8) }

        let c0 = base
        let secondBin = bins.indices.filter { binDist($0, best) >= 3 }.max { score($0) < score($1) }
        let hasSecond = secondBin.map { bins[$0].1 >= max(bins[best].1 * 0.16, Float(n * n) * 0.006) } ?? false
        let c1 = hasSecond ? norm(bins[secondBin!].0 / bins[secondBin!].1) : shiftHue(c0, by: 28)

        let thirdBin = bins.indices
            .filter { binDist($0, best) >= 3 && (!hasSecond || binDist($0, secondBin!) >= 3) }
            .max { score($0) < score($1) }
        let hasThird = thirdBin.map { bins[$0].1 >= max(bins[best].1 * 0.12, Float(n * n) * 0.005) } ?? false
        let c2 = hasThird ? norm(bins[thirdBin!].0 / bins[thirdBin!].1) : shiftHue(c0, by: -28)

        func toneDark(_ c: RGB) -> NSColor {
            var r = rich(c, 1.35)
            let l = luma(r)
            if l > 0.44 {
                r *= 0.44 / l
            } else if l < 0.24 {
                r += (RGB(repeating: 1) - r) * ((0.24 - l) / max(1 - l, 0.01)) * 0.85
            }
            return nsColor(simd_clamp(r, .zero, RGB(repeating: 1)))
        }
        func toneBright(_ c: RGB) -> NSColor {
            let r = rich(c, 1.35)
            let l = luma(r)
            let lifted = l < 0.66 ? r + (RGB(repeating: 1) - r) * ((0.66 - l) / max(1 - l, 0.01)) : r
            return nsColor(simd_clamp(lifted, .zero, RGB(repeating: 1)))
        }
        let rawOrbs = [c0, c1, c2]
        darkOrbs = rawOrbs.map(toneDark)
        brightOrbs = rawOrbs.map(toneBright)
    }
    return Light(darkOrbs: darkOrbs, brightOrbs: brightOrbs, glow: nsColor(glow), inked: nsColor(inked), gray: gray)
}

/// Rotate a color's hue by `degrees` in HSV space, keeping its saturation and value.
private func shiftHue(_ c: RGB, by degrees: Float) -> RGB {
    let hi = c.max(), lo = c.min(), d = hi - lo
    guard hi > 0.001, d > 0.001 else { return c }
    let s = d / hi
    var h: Float = hi == c.x ? (c.y - c.z) / d : hi == c.y ? 2 + (c.z - c.x) / d : 4 + (c.x - c.y) / d
    h = (h + degrees / 60).truncatingRemainder(dividingBy: 6)
    if h < 0 { h += 6 }
    let f = h - floor(h)
    let p = hi * (1 - s), q = hi * (1 - s * f), t = hi * (1 - s * (1 - f))
    return switch Int(h) % 6 {
    case 0: RGB(hi, t, p)
    case 1: RGB(q, hi, p)
    case 2: RGB(p, hi, t)
    case 3: RGB(p, q, hi)
    case 4: RGB(t, p, hi)
    default: RGB(hi, p, q)
    }
}
