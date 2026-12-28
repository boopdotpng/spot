# spot

**Spotify, with ~zero resources and very beautiful.**

A native Spotify player for Apple Silicon Macs — no Electron, no Spotify desktop app. Audio
streams directly through [librespot](https://github.com/librespot-org/librespot) in a tiny
background Rust process, paired with a Liquid Glass `⌥Space` launcher, a macOS menu bar item, a
cover-lit TUI, and a CLI. Needs Spotify Premium.

<p align="center">
  <img src="assets/launcher-dark.png" width="49%" alt="Spot Launcher home in dark mode" />
  <img src="assets/launcher-grid.png" width="49%" alt="Spot Launcher artist view in light mode" />
</p>

<p align="center">
  <img src="assets/menubar.png" width="420" alt="Spot Launcher in the macOS menu bar" />
</p>

## Footprint

Measured with `footprint` (`phys_footprint`, Activity Monitor's Memory column) while actively
streaming audio:

| Component | Memory | CPU |
| --- | --- | --- |
| `spot` (background player + Spotify Connect) | **~23 MB** | **~1%** playing, **0%** paused |
| `Spot Launcher` (`⌥Space` Liquid Glass + menu bar) | **~30–45 MB** | **0%** idle |
| TUI (`spot`, disposable terminal client) | attaches on demand | **0%** when detached |

All motion in the launcher runs on GPU Core Animation layers (never redrawing views), and the
player stops listening to audio or drawing frames the moment no UI is open.

## Install

With [Homebrew](https://brew.sh) (signed & notarized):

```sh
brew tap boopdotpng/spot
brew trust boopdotpng/spot
brew install --cask spot
```

Update anytime with `brew upgrade --cask spot`.

Or build from source (needs [Rust](https://rustup.rs) and `xcode-select --install`):

```sh
git clone https://github.com/boopdotpng/spot && spot/install.sh
```

Then run `spot` in a terminal — first-run onboarding walks you through your free Spotify app
credentials, login, optional Last.fm scrobbling, and preferences. Run `spot setup` anytime to
change them.

## The launcher (`⌥Space`) & menu bar

Press `⌥Space` from anywhere for a compact Liquid Glass bar bathed in cover-colored ambient orbs
that drift slowly to the music. The menu bar shows the current track (`click` toggles the
launcher, `⌥click` plays/pauses, right-click for controls; set `menubar = false` in
[config.toml](docs/config.md) to hide it).

- **Home:** `←` `→` browse covers, `↑` `↓` or `tab` flip between `recent` and `playlists`, `space`
  plays/pauses.
- **Search & lists:** `↑` `↓` move, `⌘1`–`⌘9` play any visible item, `⏎` plays, `⇧⏎` plays next,
  `⌘⏎` queues, `→` opens an album/artist/playlist/song, `←` or `esc` goes back. Filter search with
  `@artist`, `#playlist`, `a:album`, `s:song`, `p:podcast`, or paste a Spotify link.
- **Controls:** `⌘O` open what's playing, `⌘U` Up Next queue (`⌥↑` `⌥↓` reorder, `⌘⌫` remove),
  `⌘L` like, `⌘P` add to playlists, `⌘R` song radio, `⌘←` `⌘→` skip, `⌥⌘←` `⌥⌘→` seek ±10s,
  `⌘−` `⌘+` volume, `⌘/` all shortcuts.

Change the global hotkey with:

```sh
defaults write com.github.boopdotpng.spot.launcher hotkey cmd+shift+space
```

## The TUI (`spot`)

Attaches to the running player from any terminal (`d` or `ctrl+c` detaches while music keeps
playing). The playing cover lights the entire interface in OKLab-extracted colors and moves to the
live audio:

- **Deck:** cover art, CoreText title lettering, synced lyrics, and a remembered song waveform to
  click/drag seek.
- **Wall & records:** cover wall of recently played items and playlists (`m` switches to podcasts),
  opening into side-by-side record views.
- **Stage (`z`):** full-screen visualizer with 7 audio-reactive scenes (`←` `→` or `1`–`7` to
  switch) and floating synced lyrics.

Press `?` inside the TUI for the full keybinding sheet.

## Everything else

- **Spotify Connect:** `spot` appears as a Connect device in your phone and desktop Spotify apps
  while keeping its own queue, fades, and Last.fm scrobbling (`connect = false` to disable).
- **Command line & agents:** drive playback, search, queue, likes, and playlists from scripts via
  `spot help` (Claude Code skill in [docs/skills/spot/SKILL.md](docs/skills/spot/SKILL.md)).
- **Configuration:** audio quality, normalization, crossfade, cache size, `fps`, `menubar`, Connect, and
  custom themes live in `~/.config/spot/config.toml` — see [docs/config.md](docs/config.md).
- **Privacy:** tokens and caches stay local in `~/.config/spot` and `~/.cache/spot`.
