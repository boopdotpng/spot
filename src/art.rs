// Covers: fetched once, kept on disk, and encoded for the attached terminal at each size they're
// shown. The player has no terminal of its own, so the client asks the terminal what it can draw
// and passes that along when it attaches; the encoded ones live only as long as that terminal
// does (a new terminal needs its own copy anyway).

use ratatui_image::{FilterType, Resize, picker::{Picker, ProtocolType, cap_parser::QueryStdioOptions}, protocol::Protocol};

use crate::{canvas::Rgb, scenes::Cover, *};

/// A cover on show: which, and how many rows tall.
pub type Key = (String, u16);

enum Slot {
    Loading,
    Ready(Protocol),
    Missing,
}

/// The attached terminal's covers.
#[derive(Default)]
pub struct Art {
    picker: Option<Picker>,
    slots: HashMap<Key, (Slot, u64)>, // and the frame each was last wanted on
    frame: u64,
    loading: usize,
    wanted: Vec<Key>, // asked for this frame and not here: fetched once it's drawn
}

/// Encoded covers held, by their area in square rows (a row is a few KB of picture at most):
/// several screenfuls, some 30 MB at the outside.
const HELD: u32 = 6000;
/// Fetched at once.
const AT_ONCE: usize = 12;

/// Client side: what the terminal draws, and its cell size in pixels, as the `attach` arguments.
/// Call it on the alternate screen. Inside tmux, kitty graphics would need passthrough the player
/// can't see from here, so that's half blocks.
pub fn query_terminal() -> [String; 2] {
    // tmux doesn't answer the query, and a query left waiting would go on to eat the first key
    // and take the terminal out of raw mode: don't ask
    if std::env::var_os("TMUX").is_some() {
        return ["halfblocks".into(), "10x20".into()];
    }
    let picker = Picker::from_query_stdio_with_options(QueryStdioOptions { timeout: Duration::from_millis(500), ..Default::default() });
    let Ok(picker) = picker else { return ["halfblocks".into(), "10x20".into()] };
    let name = match picker.protocol_type() {
        _ if picker.tmux_detected() => "halfblocks",
        ProtocolType::Kitty => "kitty",
        ProtocolType::Sixel => "sixel",
        ProtocolType::Iterm2 => "iterm2",
        ProtocolType::Halfblocks => "halfblocks",
    };
    let size = picker.font_size();
    [name.into(), format!("{}x{}", size.width, size.height)]
}

/// Player side: a picker for what the client said.
pub fn picker(protocol: &str, cell: &str) -> Picker {
    let cell = cell.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let (w, h) = cell.filter(|&(w, h): &(u16, u16)| w > 0 && h > 0).unwrap_or((10, 20));
    // deprecated for apps that have a terminal to ask; ours answered in the client
    #[allow(deprecated)]
    let mut p = Picker::from_fontsize(ratatui_image::FontSize::new(w, h));
    p.set_protocol_type(match protocol {
        "kitty" => ProtocolType::Kitty,
        "sixel" => ProtocolType::Sixel,
        "iterm2" => ProtocolType::Iterm2,
        _ => ProtocolType::Halfblocks,
    });
    p
}

/// How wide a square `rows` tall is, in cells that usually aren't square.
fn columns(p: &Picker, rows: u16) -> u16 {
    let cell = p.font_size();
    ((rows as f32 * cell.height as f32 / cell.width as f32).round() as u16).max(1)
}

/// The 300 px copy, for the header over a list (320 px for a portrait, and a playlist's
/// four-album mosaic from the sidebar's 60 px one).
pub fn medium(url: &str) -> String {
    url.replacen("ab67616d0000b273", "ab67616d00001e02", 1).replacen("ab6761610000e5eb", "ab67616100005174", 1)
        .replacen("mosaic.scdn.co/60/", "mosaic.scdn.co/300/", 1)
}

/// Where an image is kept on disk: its url, flattened to a file name. Spotify's image urls name
/// the picture and its size, so a cached file never goes stale.
fn disk_path(url: &str) -> PathBuf {
    let name: String = url.split_once("://").map_or(url, |(_, rest)| rest).chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    cache_dir().join("art").join(name)
}

/// An image fetched before, from disk, marked as just shown (the least recently shown go first
/// when the covers outgrow their share of the cache).
fn cached(url: &str) -> Option<Vec<u8>> {
    let path = disk_path(url);
    let bytes = fs::read(&path).ok().filter(|b| !b.is_empty())?;
    let _ = fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    Some(bytes)
}

/// Covers written since the last pruning: every so often they're held to their budget again,
/// so a player left running for weeks stays under the limit too.
static WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// From disk if it's been fetched before, else from Spotify, kept on disk for next time.
async fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    if let Some(bytes) = cached(url) {
        return Some(bytes);
    }
    let bytes = reqwest::get(url).await.ok()?.error_for_status().ok()?.bytes().await.ok()?.to_vec();
    let path = disk_path(url);
    let _ = fs::create_dir_all(path.parent().expect("in the art directory"));
    // through a temp file, so a crash or a second fetch can't leave half an image
    let tmp = path.with_extension(format!("tmp{:08x}", rand::random::<u32>()));
    if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
    if WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 50 == 49 {
        tokio::task::spawn_blocking(prune_art);
    }
    Some(bytes)
}

/// Spotify's 64 px copy, for a thumbnail a row tall.
fn small(url: &str) -> String {
    url.replacen("ab67616d0000b273", "ab67616d00004851", 1).replacen("ab67616d00001e02", "ab67616d00004851", 1).replacen("ab6761610000e5eb", "ab6761610000f178", 1)
}

async fn fetch(url: &str, picker: Picker, rows: u16) -> Option<Protocol> {
    let size = ratatui::layout::Size::new(columns(&picker, rows), rows);
    let px = rows as u32 * picker.font_size().height as u32;
    let url = match px {
        0..=64 => small(url),
        65..=420 => medium(url),
        _ => url.to_string(),
    };
    let bytes = fetch_bytes(&url).await?;
    let encode = move || {
        let image = image::load_from_memory(&bytes).ok()?;
        // filled to the pixel: the cells are only about square
        let cell = picker.font_size();
        let image = image.resize_to_fill((size.width * cell.width) as u32, (size.height * cell.height) as u32, FilterType::Lanczos3);
        picker.new_protocol(image, size, Resize::Fit(Some(FilterType::Lanczos3))).ok()
    };
    tokio::task::spawn_blocking(encode).await.ok()?
}

/// The cover as pixels, for the scenes and for its colors.
pub async fn pixels(url: &str) -> Option<Cover> {
    const SIDE: u32 = 200;
    let bytes = fetch_bytes(&medium(url)).await?;
    let read = move || {
        let image = image::load_from_memory(&bytes).ok()?.resize_to_fill(SIDE, SIDE, FilterType::Triangle).to_rgb8();
        let px: Vec<Rgb> = image.pixels().map(|p| p.0.map(|c| c as f32 / 255.0)).collect();
        Some(Cover { side: SIDE as usize, px })
    };
    tokio::task::spawn_blocking(read).await.ok()?
}

impl Art {
    pub fn new(picker: Picker) -> Art {
        Art { picker: Some(picker), ..Default::default() }
    }

    /// The terminal speaks kitty graphics.
    pub fn kitty(&self) -> bool {
        self.picker.as_ref().is_some_and(|p| p.protocol_type() == ProtocolType::Kitty)
    }

    /// Everything encoded again: the terminal was cleared, and its copies may have gone with it.
    pub fn again(&mut self) {
        self.slots.clear();
    }

    pub fn columns(&self, rows: u16) -> u16 {
        self.picker.as_ref().map_or(rows * 2, |p| columns(p, rows))
    }

    /// The cover at `url` drawn `rows` tall with its top left at `x`, `y`, if it's here; else
    /// it's on its way. Whether it was drawn.
    pub fn draw(&mut self, f: &mut Frame, url: Option<&str>, x: u16, y: u16, rows: u16) -> bool {
        let Some(url) = url.filter(|u| !u.is_empty()) else { return false };
        let area = ratatui::layout::Rect { x, y, width: self.columns(rows), height: rows };
        if area.intersection(f.area()) != area {
            return false;
        }
        let key = (url.to_string(), rows);
        match self.slots.get_mut(&key) {
            Some((slot, seen)) => {
                *seen = self.frame;
                if let Slot::Ready(p) = slot {
                    f.render_widget(ratatui_image::Image::new(p), area);
                    return true;
                }
            }
            None => self.wanted.push(key),
        }
        false
    }
}

impl App {
    /// Start fetching what the last frame wanted and didn't have, a few at a time (what's
    /// scrolled past before its turn is never fetched), and let go of what's long off screen.
    pub fn sync_art(&mut self) {
        let art = &mut self.art;
        art.frame += 1;
        let Some(picker) = art.picker.clone() else { return };
        for key in std::mem::take(&mut art.wanted) {
            if art.loading >= AT_ONCE {
                break;
            }
            if art.slots.contains_key(&key) {
                continue;
            }
            art.loading += 1;
            art.slots.insert(key.clone(), (Slot::Loading, art.frame));
            let (tx, picker) = (self.tx.clone(), picker.clone());
            self.rt.spawn(async move {
                let image = fetch(&key.0, picker, key.1).await;
                let _ = tx.send(Msg::Art(key, image));
            });
        }
        let area = |k: &Key| k.1 as u32 * k.1 as u32;
        let mut held: u32 = art.slots.keys().map(area).sum();
        if held > HELD {
            // the longest unseen first, never one from the frame just drawn
            let mut old: Vec<(u64, Key)> = art.slots.iter().filter(|(_, (s, at))| at + 1 < art.frame && !matches!(s, Slot::Loading)).map(|(k, s)| (s.1, k.clone())).collect();
            old.sort_unstable();
            for (_, k) in old {
                if held <= HELD * 3 / 4 {
                    break;
                }
                held -= area(&k);
                art.slots.remove(&k);
            }
        }
    }

    /// A cover arrived (dropped if the terminal it was made for has gone).
    pub fn on_art(&mut self, key: Key, image: Option<Protocol>) {
        self.art.loading = self.art.loading.saturating_sub(1);
        if self.art.picker.is_some() {
            let slot = image.map_or(Slot::Missing, Slot::Ready);
            self.art.slots.insert(key, (slot, self.art.frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_mosaics_are_300() {
        assert_eq!(medium("https://mosaic.scdn.co/60/ab67616d00001e02aab67616d00001e02b"), "https://mosaic.scdn.co/300/ab67616d00001e02aab67616d00001e02b");
    }

    #[test]
    fn the_player_gets_what_the_client_saw() {
        let p = picker("kitty", "16x34");
        assert_eq!(p.protocol_type(), ProtocolType::Kitty);
        assert_eq!(columns(&p, 3), 6);
    }

    #[test]
    fn anything_else_is_half_blocks() {
        for (protocol, cell) in [("nonsense", "0x0"), ("halfblocks", "x")] {
            let p = picker(protocol, cell);
            assert_eq!(p.protocol_type(), ProtocolType::Halfblocks);
            assert_eq!(columns(&p, 3), 6);
        }
    }

    #[test]
    fn kitty_art_is_sent_once_and_only_placed_after_that() {
        use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
        let image = image::DynamicImage::new_rgb8(64, 64);
        let p = picker("kitty", "16x34");
        let proto = p.new_protocol(image, ratatui::layout::Size::new(6, 3), Resize::Fit(None)).unwrap();
        let area = Rect::new(0, 0, 6, 3);
        let frame = || {
            let mut buf = Buffer::empty(area);
            ratatui_image::Image::new(&proto).render(area, &mut buf);
            buf.content().iter().map(|c| c.symbol().to_string()).collect::<String>()
        };
        assert!(frame().contains("\x1b_G"));
        let second = frame();
        assert!(!second.contains("\x1b_G"));
        assert!(second.contains('\u{10EEEE}'));
    }
}
