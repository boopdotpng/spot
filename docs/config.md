# Config

spot reads `~/.config/spot/config.toml` (`$XDG_CONFIG_HOME/spot/config.toml` if that's set). The
file is optional, and so is every key in it.

Onboarding writes it with every setting commented out, and sets the ones you change; uncomment one to change it. Leaving
them commented means you pick up new defaults.

spot reads it when the player starts, so run `spot quit` and start it again after editing it. A
mistake in the file shows as a message on the TUI's status line and in the log, and that setting
keeps its default.

## Settings

| Key | Default | Values | What it does |
| --- | --- | --- | --- |
| `client_id` | none | your Spotify app's client id, in quotes | Saved here by onboarding (`spot setup`). `SPOT_CLIENT_ID` overrides it. |
| `quality` | `320` | `96`, `160`, `320` | Audio quality in kbps. 320 is the most librespot can stream. |
| `cache_gb` | `1.5` | `0` or above; decimals work | How much spot keeps on disk in `~/.cache/spot`, all told. Covers get a tenth of it, least recently shown dropped first; played songs fill what the rest leaves, least recently played dropped first. `0` keeps no songs. `audio_cache_gb`, its old name, still works. `SPOT_CACHE_GB` overrides it. |
| `normalize` | `true` | `true`, `false` | Play every song at about the same loudness, using Spotify's loudness data. |
| `crossfade` | `0` | `0` to `12` | Blend the end of each song into the start of the next, in seconds. `0` turns it off (gapless playback). Podcasts don't crossfade. |
| `lastfm` | `true` | `true`, `false` | Scrobble to Last.fm, once `spot setup` has connected it. `false` never calls Last.fm, keys saved or not (from December 1, 2026, Last.fm's API keys need Last.fm Pro). |
| `autoplay` | `true` | `true`, `false` | When the list (and the queue) runs out, carry on with Spotify's radio for the last song, as the Spotify apps do. `false` stops there; play starts the last song again. |
| `connect` | `true` | `true`, `false` | Show up as a device in your other Spotify apps (your phone, the desktop app), under Spotify Connect. From one of them you can play something on spot, move what's playing to it, pause, skip, seek, set its volume and queue songs; spot's own list and queue stay its own. Starting something in spot makes it the device playing, as in any Spotify app. |
| `device_name` | `"spot"` | a name, in quotes | What those apps call it. |
| `fps` | `30` | `0` to `60` | How smoothly the TUI moves to the music, in frames a second. `0` holds it still: it draws once a second, for the clock. |
| `menubar` | `true` | `true`, `false` | Show the playing song and quick controls in the macOS menu bar (Spot Launcher). Set to `false` to disable the menu bar item completely. |

```toml
client_id = "0123456789abcdef0123456789abcdef"
quality = 320
cache_gb = 1.5
normalize = true
crossfade = 0
lastfm = false
autoplay = true
connect = true
device_name = "spot"
fps = 30
menubar = true
```

`client_id` goes above any section, like every key in this table. Installs from before
config.toml keep theirs in `~/.config/spot/client_id`, which still works.

## Themes

The TUI takes its colors from the playing song's cover. `ctrl+t` goes on from those to fixed
themes and around again, and the one picked is remembered.

The built-in themes are `desert`, `lagoon`, `moss`, `iris`, `blossom`, `mint` and `sorbet`. A
`[themes.<name>.dark]` or `[themes.<name>.light]` section changes one of those, or adds a new one
to the end of the `ctrl+t` cycle. Light or dark follows your terminal (`SPOT_THEME=light` or `dark` forces it).

- Changing a built-in: name only the colors to change.
- A new theme: unnamed colors come from `desert`. With no `.light` section, its dark colors are
  used for both.

Colors are written `"#rrggbb"`.

| Color | Used for |
| --- | --- |
| `accent` | focus, what's playing |
| `accent2` | the context's name |
| `deep` | unfocused selection, progress track |
| `hl` | focused selection background |
| `text` | text |
| `sub` | secondary text |
| `dim` | borders, durations |
| `gold` | shuffle, repeat, prompt labels |
| `pink` | Liked Songs |
| `err` | errors |

```toml
# a brighter accent for moss
[themes.moss.dark]
accent = "#88cc55"

# a new theme
[themes.midnight.dark]
accent = "#7aa2f7"
text = "#c0caf5"
sub = "#7982a9"
```
