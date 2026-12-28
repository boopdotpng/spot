// Minimal macOS menu bar item: tiny template SF Symbol + smart-truncated "Track — Artist".
// Left-click toggles the launcher, Option-click plays/pauses, right-click opens a compact menu.

import AppKit

@MainActor
final class StatusBar: NSObject {
    private var item: NSStatusItem?
    private weak var launcher: Launcher?
    private var lastKey: String?

    var showText: Bool {
        get { UserDefaults.standard.object(forKey: "menubarText") == nil ? true : UserDefaults.standard.bool(forKey: "menubarText") }
        set {
            UserDefaults.standard.set(newValue, forKey: "menubarText")
            lastKey = nil
            update(launcher?.now)
        }
    }

    init(launcher: Launcher) {
        self.launcher = launcher
        super.init()
        guard !Demo.on else { return }
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(screensChanged),
            name: NSApplication.didChangeScreenParametersNotification,
            object: nil
        )
        setEnabled(readMenubarConfig())
        update(nil)
    }

    @objc private func screensChanged() {
        lastKey = nil
        update(launcher?.now)
    }

    /// Available text width in the menu bar for the active screen: tighter on notched MacBooks
    /// so macOS never hides the item behind the notch, generous on wide/external displays.
    private func maxTextWidth() -> CGFloat {
        let screen = item?.button?.window?.screen ?? NSScreen.main
        guard let screen else { return 340 }
        let rightOfNotch = screen.auxiliaryTopRightArea?.width ?? 0
        if rightOfNotch > 0 {
            return max(160, min(rightOfNotch - 260, 320))
        }
        return max(260, min(screen.frame.width * 0.28, 520))
    }

    func setEnabled(_ on: Bool) {
        guard !Demo.on else { return }
        if on {
            if item == nil {
                let s = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
                if let btn = s.button {
                    btn.imagePosition = .imageLeading
                    btn.target = self
                    btn.action = #selector(clicked(_:))
                    btn.sendAction(on: [.leftMouseUp, .rightMouseUp])
                }
                item = s
                lastKey = nil
            }
        } else if let existing = item {
            NSStatusBar.system.removeStatusItem(existing)
            item = nil
            lastKey = nil
        }
    }

    func update(_ now: Now?) {
        if let n = now {
            setEnabled(n.menubar)
        } else {
            setEnabled(readMenubarConfig())
        }
        guard let btn = item?.button else { return }
        let maxW = maxTextWidth()
        let key = "\(now?.uri ?? "")|\(now?.playing ?? false)|\(showText)|\(Int(maxW))"
        guard key != lastKey else { return }
        lastKey = key

        let symbolName: String
        let symbolSize: CGFloat
        if let n = now {
            symbolName = n.playing ? "waveform" : "pause.fill"
            symbolSize = n.playing ? 12.5 : 10.5
        } else {
            symbolName = "music.note"
            symbolSize = 12.5
        }
        guard showText, let n = now else {
            let cfg = NSImage.SymbolConfiguration(pointSize: symbolSize, weight: .medium)
            let img = NSImage(systemSymbolName: symbolName, accessibilityDescription: "Spot")?.withSymbolConfiguration(cfg)
            img?.isTemplate = true
            btn.image = img
            btn.attributedTitle = NSAttributedString(string: "")
            btn.toolTip = now.map { "\($0.name) — \($0.artists)" } ?? "Spot"
            return
        }

        let font = NSFont.menuBarFont(ofSize: 12.5)
        let lead = n.artists.components(separatedBy: ", ").first ?? n.artists
        let (title, artist) = fitMenuText(
            title: cleanTrackTitle(n.name).lowercased(),
            artist: lead.lowercased(),
            font: font,
            maxWidth: maxW
        )

        let primaryAlpha: CGFloat = n.playing ? 1.0 : 0.60
        let secondaryAlpha: CGFloat = n.playing ? 0.62 : 0.40

        // Render symbol + text into a single template NSImage so macOS tints it with the menu bar's
        // actual foreground color (white over dark/colored wallpapers even in Light mode) while
        // preserving the dimmer alpha for the artist and paused state.
        let out = NSMutableAttributedString(string: title, attributes: [
            .font: font,
            .foregroundColor: NSColor.black.withAlphaComponent(primaryAlpha),
        ])
        if !artist.isEmpty {
            out.append(NSAttributedString(string: " — \(artist)", attributes: [
                .font: font,
                .foregroundColor: NSColor.black.withAlphaComponent(secondaryAlpha),
            ]))
        }
        let cfg = NSImage.SymbolConfiguration(pointSize: symbolSize, weight: .medium)
            .applying(.init(paletteColors: [NSColor.black.withAlphaComponent(primaryAlpha)]))
        let sym = NSImage(systemSymbolName: symbolName, accessibilityDescription: "Spot")?.withSymbolConfiguration(cfg)

        let textSize = out.size()
        let symSize = sym?.size ?? .zero
        let gap: CGFloat = sym != nil ? 5 : 0
        let barH: CGFloat = 22
        let totalW = ceil(symSize.width + gap + textSize.width)
        let img = NSImage(size: NSSize(width: totalW, height: barH), flipped: false) { _ in
            if let sym {
                let sy = ((barH - symSize.height) / 2).rounded()
                sym.draw(in: NSRect(x: 0, y: sy, width: symSize.width, height: symSize.height))
            }
            let ty = ((barH - textSize.height) / 2 + 0.5).rounded()
            out.draw(at: NSPoint(x: symSize.width + gap, y: ty))
            return true
        }
        img.isTemplate = true
        btn.image = img
        btn.attributedTitle = NSAttributedString(string: "")
        btn.toolTip = "\(n.name) — \(n.artists)\nClick to open Spot · ⌥Click to play/pause"
    }

    @objc private func clicked(_ sender: NSStatusBarButton) {
        guard let l = launcher, let e = NSApp.currentEvent else { return }
        if e.type == .rightMouseUp || e.modifierFlags.contains(.control) {
            showMenu(from: sender)
            return
        }
        if e.modifierFlags.contains(.option) {
            l.togglePlay()
            return
        }
        if l.panel.isVisible && !l.hiding { l.hide() } else { l.show() }
    }

    private func showMenu(from btn: NSStatusBarButton) {
        guard let l = launcher else { return }
        let m = NSMenu()
        if let n = l.now {
            let head = NSMenuItem(title: "\(n.name) — \(n.artists)", action: nil, keyEquivalent: "")
            head.isEnabled = false
            m.addItem(head)
            m.addItem(.separator())
            m.addItem(MenuItem(title: n.playing ? "Pause" : "Play") { l.togglePlay() })
            m.addItem(MenuItem(title: "Next Song") { l.skip(1) })
            m.addItem(MenuItem(title: "Previous Song") { l.skip(-1) })
            if n.uri.hasPrefix("spotify:track:") {
                m.addItem(MenuItem(title: n.liked ? "Remove from Liked Songs" : "Add to Liked Songs") { l.toggleLike(playing: true) })
            }
            m.addItem(.separator())
        }
        m.addItem(MenuItem(title: "Open Spot Launcher") { l.show() })
        let textItem = MenuItem(title: showText ? "Icon Only in Menu Bar" : "Show Track in Menu Bar") { [weak self] in
            self?.showText.toggle()
        }
        m.addItem(textItem)
        m.addItem(.separator())
        m.addItem(MenuItem(title: "Quit Spot Launcher") { NSApp.terminate(nil) })
        item?.menu = m
        btn.performClick(nil)
        item?.menu = nil
    }
}

/// Strip noisy suffixes ("(feat. X)", "- Remastered 2009", "(Radio Edit)") for compact display.
func cleanTrackTitle(_ s: String) -> String {
    let lower = s.lowercased()
    var end = s.endIndex
    for token in [" (feat", " (ft.", " (with ", " [feat", " [with ", " feat. "] {
        if let r = lower.range(of: token), r.lowerBound < end { end = r.lowerBound }
    }
    if let r = lower.range(of: " - "), r.lowerBound < end {
        let tail = lower[r.lowerBound...]
        if tail.contains("remaster") || tail.contains("version") || tail.contains("radio edit") || tail.contains("deluxe") {
            end = r.lowerBound
        }
    }
    let clean = s[..<end].trimmingCharacters(in: .whitespaces)
    return clean.isEmpty ? s : clean
}

/// Fit `title` and `artist` within `maxWidth` points, sharing unused space and breaking cleanly
/// on word boundaries when truncation is needed.
func fitMenuText(title rawTitle: String, artist rawArtist: String, font: NSFont, maxWidth: CGFloat) -> (String, String) {
    func measure(_ s: String) -> CGFloat {
        ceil((s as NSString).size(withAttributes: [.font: font]).width)
    }
    let sep = " — "
    let sepW = rawArtist.isEmpty ? 0 : measure(sep)
    let titleW = measure(rawTitle)
    let artistW = rawArtist.isEmpty ? 0 : measure(rawArtist)
    if titleW + sepW + artistW <= maxWidth {
        return (rawTitle, rawArtist)
    }
    let artistBudget = rawArtist.isEmpty ? 0 : min(artistW, max(84, (maxWidth - sepW) * 0.34))
    let titleBudget = max(72, maxWidth - sepW - artistBudget)
    let title = trimPixels(rawTitle, font: font, maxWidth: titleBudget)
    let leftover = max(0, titleBudget - measure(title))
    let artist = rawArtist.isEmpty ? "" : trimPixels(rawArtist, font: font, maxWidth: artistBudget + leftover)
    return (title, artist)
}

func trimPixels(_ s: String, font: NSFont, maxWidth: CGFloat) -> String {
    func measure(_ t: String) -> CGFloat {
        ceil((t as NSString).size(withAttributes: [.font: font]).width)
    }
    if measure(s) <= maxWidth { return s }
    let chars = Array(s)
    var lo = 1, hi = chars.count
    while lo < hi {
        let mid = (lo + hi + 1) / 2
        let cand = String(chars[..<mid]).trimmingCharacters(in: .whitespacesAndNewlines) + "…"
        if measure(cand) <= maxWidth { lo = mid } else { hi = mid - 1 }
    }
    var cut = String(chars[..<lo])
    if lo < chars.count, chars[lo] != " ",
       let space = cut.lastIndex(of: " "),
       cut.distance(from: cut.startIndex, to: space) * 10 >= lo * 6
    {
        cut = String(cut[..<space])
    }
    let trailing = CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: ".,;:-–—([{"))
    while let last = cut.unicodeScalars.last, trailing.contains(last) {
        cut.unicodeScalars.removeLast()
    }
    return cut.isEmpty ? String(chars.prefix(1)) + "…" : cut + "…"
}

/// Read top-level `menubar = false` from ~/.config/spot/config.toml (respecting XDG_CONFIG_HOME).
/// Defaults to true when omitted or unreadable.
func readMenubarConfig() -> Bool {
    let base = ProcessInfo.processInfo.environment["XDG_CONFIG_HOME"]
        .flatMap { $0.isEmpty ? nil : $0 } ?? (NSHomeDirectory() + "/.config")
    let path = base + "/spot/config.toml"
    guard let text = try? String(contentsOfFile: path, encoding: .utf8) else { return true }
    for raw in text.split(separator: "\n", omittingEmptySubsequences: false) {
        let line = raw.trimmingCharacters(in: .whitespaces)
        if line.hasPrefix("[") { break }  // stop at first [section]
        guard line.hasPrefix("menubar") else { continue }
        let rest = line.dropFirst("menubar".count).trimmingCharacters(in: .whitespaces)
        guard rest.hasPrefix("=") else { continue }
        let val = rest.dropFirst().split(separator: "#", maxSplits: 1).first?
            .trimmingCharacters(in: .whitespaces) ?? ""
        if val == "false" { return false }
        if val == "true" { return true }
    }
    return true
}
