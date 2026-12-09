# spot

Tiny Spotify TUI for the Mac: playlists, Liked Songs, search, albums, artists and podcasts, with
audio streamed by [librespot](https://github.com/librespot-org/librespot), so no Spotify app is
needed, and a command line for scripts and agents. The player keeps playing in the background;
the TUI attaches to it from any terminal. Needs Spotify Premium and an Apple Silicon Mac.

![spot playing an album in Ghostty](assets/screenshot.png)

## Install

With [Homebrew](https://brew.sh):

    brew tap boopdotpng/spot
    brew trust boopdotpng/spot
    brew install --cask spot

That installs `spot`, and the ⌥Space launcher to `/Applications`; both are signed and notarized
by Apple. `brew upgrade --cask spot` updates them together and restarts a running player on the
new build, still playing. `brew trust` is Homebrew's step for a tap that isn't its own, and
`--cask` matters: Homebrew has an unrelated `spot` formula. `brew install --cask
boopdotpng/spot/spot` does all three in one line. Then run `spot` in a terminal: see
[First run](#first-run).

### Build from source

You need a Rust toolchain (https://rustup.rs) and the Xcode command line tools
(`xcode-select --install`):

    git clone https://github.com/boopdotpng/spot && spot/install.sh

That installs `spot` to `~/.local/bin` (set `SPOT_INSTALL_DIR` to change), and the ⌥Space
launcher to `~/Applications` (`--no-launcher` leaves it out). The first build takes a few
minutes. To update, `git pull` and run `install.sh` again: it restarts a running player on the
new build, still playing. Use one or the other: with both, the launcher starts the one in
`~/.local/bin`.

Using Claude Code or Codex? Point it at this repo and ask it to build and install spot:
[AGENTS.md](AGENTS.md) tells it how.

### The launcher

The launcher is a Spotlight-style bar on Liquid Glass: ⌥Space from any app, type, ⏎ plays (⌘⏎
queues, → opens an album, playlist or artist, and typing inside one finds among its songs (← or esc
goes back to the search you came from), ⌘L likes the highlighted song (or the playing one)
or unlikes it, ⌘P turns the bar to your playlists to add it to (✓ where it already is; ⏎ adds,
or takes it out of a ✓ one, and esc goes back), ⌘R opens the highlighted song's radio (or the
playing one's; ⏎ on a song in it plays the radio from there), ⌘C copies a link, ⌥⌘S and ⌥⌘R
turn shuffle and repeat, ⌘↑ ⌘↓ jump to the first or last row, esc, ⌘W or ⌘Q closes). Liked songs
carry a small heart, and the bar at the bottom has one for the playing song. With the mouse, a
song plays on a click (⌘-click queues), an album, playlist or artist opens, a row's cover plays it
whole, and a right click has the rest; two fingers to the right or the mouse's back button go
back. It starts at login; `spot setup` turns it off (opening Spot Launcher turns it back on), and
`defaults write com.github.boopdotpng.spot.launcher hotkey cmd+shift+space` changes its key.

## First run

Run `spot` in a terminal. Until spot is set up, it walks you through it, one step at a time:

1. **Your Spotify app.** spot plays through a free developer app of your own; it opens the
   dashboard and says what to fill in.
2. **Log in.** Two approvals in the browser: one for your app, one for the audio. Then a song
   plays, so you know the sound works.
3. **Last.fm**, if you scrobble (optional; from December 1, 2026, Last.fm's API keys need Last.fm Pro).
4. **A few choices:** audio quality, even loudness, cache size, theme.

Each step is saved as it's done, so stopping part way picks up there next time. `spot setup` goes
through it again, offering to keep what's set. Over ssh, it shows the links instead of opening
them: open one on your computer, and paste the address of the page it ends on (which won't load)
back into the terminal.

To log out, `spot quit` and delete `~/.cache/spot/refresh_token` and
`~/.cache/spot/credentials.json`. `SPOT_CLIENT_ID` overrides the saved app, and `SPOT_REDIRECT`
the redirect URI (`http://127.0.0.1:19872/login`, which the app must list).

## Last.fm

Scrobbling is on once onboarding has connected Last.fm (`spot setup` turns it on or off). The keys
are in `~/.config/spot/lastfm`, one per line (or `LASTFM_API_KEY` and `LASTFM_SECRET`);
`lastfm = false` in [config.toml](docs/config.md) (or `SPOT_LASTFM=off`) turns scrobbling off without
deleting them: spot never calls Last.fm then. From December 1, 2026, Last.fm's API keys need
Last.fm Pro, so turn it off if yours lapses.

Last.fm's rules apply: tracks over 30s scrobble once you've played half of them or 4 minutes,
whichever comes first. Only time actually playing counts, so seeking ahead doesn't. The song
shows as "now playing" on your profile while it plays. Scrobbles that can't be sent (offline)
wait in `~/.cache/spot/scrobbles` and go out later.

## The TUI

`spot` opens it. The sidebar lists your playlists (or podcasts), the right pane the open list,
and the player runs along the bottom with the playing song's cover (drawn with kitty graphics,
sixels or iTerm2 images where the terminal has them, half blocks elsewhere). The status line
shows what's next, notices, and the search and find prompts. Colors come from a theme (`ctrl+t`),
light or dark following the terminal.

| key | action |
|---|---|
| `/` | search as you type (`enter` plays the top result, or whichever one the cursor's on: a song, or an album from its first; an artist is opened. `tab` goes into the results without playing, `↑`/`↓` move while typing, `esc` goes back) |
| `enter` | play song (the rest of the list plays after it) · open album / artist / card |
| `ctrl+f` | filter the open list; `enter` plays the match but keeps the whole list playing, `esc` closes |
| `space` | pause / resume (with a short volume fade); right after launch, resumes what was playing at quit |
| `s` | shuffle on/off |
| `r` | repeat: off → repeat list → repeat one song |
| `P` | play the whole open list (from a random song if shuffle is on); on an artist's overview, shuffle every song they have |
| `n` / `p` | next / previous (previous restarts the song if >3s in) |
| `,` / `.` | seek −10s / +10s |
| `+` / `-` | volume |
| `o` | jump to the list that's playing |
| `e` | add the highlighted song to the queue (queued songs play before the list carries on) |
| `L` | like the highlighted song (or the playing one, from the sidebar), or unlike it if it's liked |
| `t` | add the highlighted song (or the playing one) to Liked Songs and your playlists: a picker of every list you can add to, ✓ where it already is. Type to filter, `tab` marks several, `enter` adds to the marked ones (or the one under the cursor; on a ✓ row it takes the song out), `esc` closes |
| `Q` | up next: the queue, then the rest of the list. `enter` plays a song from it now, `x` removes a queued one |
| `m` | switch the sidebar between playlists and podcasts |
| `*` | pin the highlighted playlist to the top of the sidebar, or unpin it |
| `a` / `A` | go to the album / artist of the highlighted song (or the playing one, from the sidebar) |
| `R` | open the highlighted song's radio (or the playing one's) |
| `y` | copy the highlighted song's link (or the playing one's) |
| `v` | how the open list is shown: on one of your playlists, its order (newest added first → oldest first → as listed; remembered); on an artist page, overview → all songs → discography |
| `f` | on an artist's overview or discography: all → albums (incl. EPs) → singles (remembered) |
| `esc`, `backspace`, `[` | back to the previous list |
| `]` | forward again |
| `tab`, `h`/`l`, `←`/`→` | switch pane (on cards, `h`/`l` move card to card; left off a line's first card goes to the sidebar; on a search's results or an artist's page, `tab` and `shift+tab` jump from section to section) |
| `j`/`k`, `↑`/`↓`, `ctrl+n`/`ctrl+p`, `ctrl+d`/`ctrl+u`, `pgup`/`pgdn` | move (`ctrl+n`/`ctrl+p` and the arrows also work in the search, find and playlist prompts) |
| `g` / `M` / `G` (also `home` / `end`) | jump to top / middle / bottom of the list |
| `ctrl+t` | next theme (desert, lagoon, moss, iris, blossom, mint, sorbet, and yours); remembered |
| `?` | key help (any key closes it) |
| `q` | quit |
| `d`, `ctrl+c` | detach the TUI; music keeps playing (`spot` brings it back) |

Media keys and the macOS Now Playing widget work too. spot is also a Spotify Connect device: your
phone and the desktop app list it, and from them you can play something on it, move what's playing
to it, pause, skip, seek, set its volume and queue songs. `connect = false` in `config.toml` turns
that off; `device_name` renames it.

## Command line

Only one spot plays at a time. Running `spot` starts the background player if needed and opens
its TUI; when it's already playing, `spot` attaches to that same player (taking the TUI from any
other terminal). The other commands control the running spot. They're made for scripts
and agents (an LLM can drive it from `spot help` alone), so everything is named by its uri:

    spot status                      # what's playing, the list, modes, volume, the queue, what's next
    spot library                     # Liked Songs, your playlists, the podcasts you follow
    spot search daft punk            # songs; --type album|artist|playlist|show|episode, -n 20
    spot play spotify:track:…        # plays now, then the queue and the list carry on
    spot play spotify:album:…        # album / artist / playlist / show: replaces the list (--from <song uri>)
    spot queue <uri>…                # sets the whole queue, in order; `spot queue clear` empties it
    spot set paused=yes volume=40 shuffle=on repeat=all seek=1:30
    spot next | prev
    spot watch                       # a line per event, as it happens

Spotify's field filters work in searches: `spot search 'artist:radiohead year:1997' --type album`.
Spotify links work anywhere a uri does. Exit code 3 means spot isn't running; `spot start`
starts it without a TUI. `spot clean` clears the caches (songs, lists and covers) with the player
stopped; the login, settings, the resume point and unsent scrobbles stay.

The queue is spot's own, like Spotify's: songs in it play in order before the list you're
playing carries on, and it's kept across restarts. When the list and the queue run out, spot
carries on with the last song's radio, as the Spotify apps do (`autoplay = false` in
config.toml stops there instead).

`spot watch` prints a line per event: `track` (a new song), `playing`, `paused`, `modes`
(shuffle or repeat changed), `skip` (a media key skipped or seeked), `end` (nothing left to
play; with `autoplay` on, the last song's radio carries on right after) and `ending`, sent 30 seconds (`--before`) before a song ends with what's next, so
there's time to change the queue. It works as a monitor target for agents.

### Claude Code

The repo ships a skill ([`docs/skills/spot`](docs/skills/spot/SKILL.md)) so Claude Code can play music for you. To use it
in every project, copy it from your clone:

    mkdir -p ~/.claude/skills && cp -r docs/skills/spot ~/.claude/skills/

### In the background

`spot start` starts the player in the background with no TUI and returns once it's ready, so a
script or an agent (Claude Code's Bash tool, say) can start it and carry on; `spot` attaches the
TUI later. `spot quit` stops it, keeping the resume point. Set it up once by running `spot` in a
terminal first. `spot --headless` is the same in the foreground, for a launchd service. Media keys
and Now Playing work with no TUI attached, and then spot draws nothing.

The CLI and the TUI drive the same player, so they work at the same time: the TUI shows what the
CLI changed. It talks to spot over a Unix socket at `~/.cache/spot/sock`, and the TUI is a client
on that socket too: closing the terminal never stops the music.

## Podcasts

`m` switches the sidebar to podcasts: **Continue listening** (episodes part way through, last
played first), **New episodes** (the latest few unheard ones of each show you follow, newest
first), then the shows you follow, which you follow in Spotify itself. Opening a show lists its
episodes, newest first, with their dates and what's left of them.

Episodes pick up where you left off, and count as played in their last minute. That's kept in
`~/.cache/spot/episodes` and isn't shared with Spotify's apps, and `spot clean` leaves it alone.
They play in list order, so the next one is older, whatever shuffle says. They don't scrobble.
`a` or `A` on one opens its show. Audio is what Spotify streams for podcasts, usually 96 kbps.
Video podcasts play as audio if Spotify has an audio version.

## Config

Audio quality, the song cache's size, loudness normalization and your own colors are set in
`~/.config/spot/config.toml`. See [docs/config.md](docs/config.md) for every key.

## Notes

- **Shuffle** is a uniform Fisher–Yates shuffle of the whole list (OS-seeded ChaCha RNG):
  every order is equally likely, no artist/popularity weighting. The playing song stays first.
  With repeat on, each pass through the list gets a fresh shuffle.
- **Artists** open on an overview: popular songs, then their discography, what they appear on
  and related artists as cards, as many to a line as the terminal fits. `P` there shuffles every
  song they have. `v` goes on to every song (albums + singles/EPs, newest first, duplicate
  single/album versions removed: find, sort and play from here) and to the discography.
- **Search** (`/`) shows the top result, songs, artists and albums on one page.
- **Quality**: 320 kbps Ogg Vorbis by default (`quality` in [config.toml](docs/config.md)), the highest librespot can stream. Spotify's lossless (FLAC)
  isn't exposed to third-party/Connect players, so librespot can't select it.
- Audio: librespot (no Spotify app needed).
- Playlist list, Liked Songs, search, podcasts: Web API through your own Spotify app (see First run).
- Playlist / album / artist contents: Spotify's internal metadata endpoints (dev-mode Web API
  apps can't read playlists you don't own).
- Login state lives in `~/.cache/spot` (delete it to log out).
- **Logs**: a detailed log (spot + librespot at debug, including why a track failed to play) is
  always written to `~/.cache/spot/log`; the previous run's is kept as `log.1`.
- **Startup**: playlists, Liked Songs and playlist contents are cached in `~/.cache/spot`, so
  they show instantly and refresh in the background (usually one request to confirm Liked Songs
  is current). The audio session connects in the background too.
- **Albums & artists** you've opened before (track lists and releases) also show instantly from
  the cache and refresh in the background.
- **Audio cache**: played songs are kept in `~/.cache/spot/audio` (as streamed, encrypted), so
  replaying them starts instantly without the network. The whole cache (songs, covers, lists)
  stays under 1.5 GB: covers get a tenth, least recently shown dropped first, and songs fill the
  rest, least recently played dropped first. Set `cache_gb` in [config.toml](docs/config.md) to
  change it (`0` keeps no songs).
- **`spot clean`** clears the caches (songs, playlist / album / artist lists, covers). Login,
  settings, the resume point and unsent scrobbles are kept.
- **Resume**: quitting saves the list, the queue, shuffle/repeat and position; next launch shows that song
  paused and preloads it once connected, so `space` starts it right away.
- **Colors**: light or dark follows the terminal (`SPOT_THEME=light|dark` forces it), and
  switches live in terminals that report it. The sidebar and status line get a faint tint of the
  terminal's background when it supports truecolor.
- **Battery**: with no TUI attached spot draws nothing. Attached, it draws only when something
  changes: once a second while playing (the clock and the progress bar), never while paused.

## Releasing

Bump `version` in `Cargo.toml` (and run `cargo build` so `Cargo.lock` follows), commit, then
write the release notes (markdown) and tag with them:

    git tag -a v2.3.1 --cleanup=verbatim -F notes.md

(`--cleanup=verbatim` keeps the `## ` headings, which git would otherwise strip as comments.)
Then `./release.sh`. It builds spot with `--profile dist` (the fully optimized build, a few
minutes) and the launcher, signs both with the Developer ID, has Apple notarize them, staples
the launcher, and publishes the release: `spot-X.zip` (both, for the cask) and
`Spot-Launcher.zip` (the launcher alone), with the tag's message as the notes. It pushes master and
the tag, and points the cask in [homebrew-spot](https://github.com/boopdotpng/homebrew-spot) at
the new zip. It needs the `Developer ID Application` identity in the keychain and notarytool's
`spot-notary` profile (`xcrun notarytool store-credentials`); `SPOT_SIGN_ID`, `SPOT_NOTARY` and
`SPOT_TAP_DIR` change them. The GitHub release workflow is off (`gh workflow enable release`).
