// Spotify Connect: spot shows up as a device in the other Spotify apps, which can then play
// something on it, pause, skip, seek, set its volume and queue songs. Only that: spot's own list
// and queue stay in charge. librespot-connect's Spirc would take the player over, so this talks
// to the dealer (Spotify's websocket for pushes) itself, after librespot-connect 0.8's spirc.rs.
// Commands become Msg::Remote and run like keys do; what spot plays goes back as the device's
// state (`report`, called after each batch of messages, sends only what changed).

use crate::*;
use futures_util::StreamExt;
use librespot_core::dealer::{
    manager::Reply,
    protocol::{Command, Message, Request},
};
use librespot_protocol::{
    connect::{
        Capabilities, ClusterUpdate, Device, DeviceInfo, MemberType, PutStateReason, PutStateRequest, SetVolumeCommand,
    },
    devices::DeviceType,
    media::AudioQuality,
    player::{ContextIndex, ContextPlayerOptions, PlayOrigin, PlayerState, ProvidedTrack, Restrictions, Suppressions},
    transfer_state::TransferState,
};
use protobuf::{EnumOrUnknown, MessageField};
use tokio::sync::mpsc as tmpsc;

/// What the other apps are told spot is playing.
#[derive(Clone, PartialEq, Default)]
pub struct Now {
    pub track: Option<String>,
    pub context: String, // the list's uri; empty for one that has none (a search)
    pub playing: bool,
    pub pos_ms: u64,
    pub ms: u64,
    pub vol: u16,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub next: Vec<(String, bool)>, // what plays after it: uri, and whether it's from the queue
}

/// A command from another Spotify app.
pub enum Remote {
    /// Play a list (from `track`, else its start), or just `track` when there's no list spot
    /// can play; at `at` ms, paused if `paused` (a transfer of something paused).
    Play { context: Option<String>, track: Option<String>, at: u64, paused: bool },
    Pause,
    Resume,
    Seek(u64),
    Next,
    Prev,
    Volume(u16),
    Shuffle(bool),
    Repeat { context: Option<bool>, track: Option<bool> },
    Queue(String),
    /// Another device took over playing.
    Inactive,
}

/// How many songs after the current one the other apps are shown.
const NEXT: usize = 20;
/// Changes are sent together once this passes without another.
const SETTLE: Duration = Duration::from_millis(200);
/// Just after taking over, the cluster can still name the device it took over from.
const GRACE: Duration = Duration::from_secs(3);

/// The app's end: where `report` sends the state to.
pub struct Connect {
    tx: tmpsc::UnboundedSender<Now>,
    last: Now,
    at: Instant, // when `last` was sent
}

impl Connect {
    /// Register `s` as a device named `name`, and keep it up to date until this is dropped.
    pub fn start(s: Session, app: mpsc::Sender<Msg>, name: String, now: Now) -> Connect {
        let (tx, rx) = tmpsc::unbounded_channel();
        let req = request(&s, name, now.vol);
        let task = Task { s, req, app, now: now.clone(), ready: false, active_at: None };
        tokio::spawn(task.run(rx));
        Connect { tx, last: now, at: Instant::now() }
    }

    /// Tell the other apps about `now`, if it changed: a different song or mode, or a position
    /// that isn't where playing on from the last one would have got to (a seek).
    pub fn report(&mut self, now: Now) {
        let expect = self.last.pos_ms + if self.last.playing { self.at.elapsed().as_millis() as u64 } else { 0 };
        let same = Now { pos_ms: 0, ..now.clone() } == Now { pos_ms: 0, ..self.last.clone() };
        if same && now.pos_ms.abs_diff(expect) < 1500 {
            return;
        }
        let _ = self.tx.send(now.clone());
        self.last = now;
        self.at = Instant::now();
    }
}

/// The device spot is, as the connect-state service is told.
fn request(s: &Session, name: String, vol: u16) -> PutStateRequest {
    let info = DeviceInfo {
        can_play: true,
        volume: vol as u32,
        name,
        device_id: s.device_id().to_string(),
        device_type: EnumOrUnknown::new(DeviceType::COMPUTER),
        device_software_version: librespot_core::version::SEMVER.to_string(),
        spirc_version: librespot_core::version::SPOTIFY_SPIRC_VERSION.to_string(),
        client_id: s.client_id(),
        capabilities: MessageField::some(Capabilities {
            volume_steps: 64,
            gaia_eq_connect_id: true,
            can_be_player: true,
            needs_full_player_state: true,
            is_observable: true,
            is_controllable: true,
            supports_gzip_pushes: true,
            supported_types: vec!["audio/episode".into(), "audio/track".into()],
            supports_playlist_v2: true,
            supports_transfer_command: true,
            supports_command_request: true,
            supports_set_options_command: true,
            supported_audio_quality: EnumOrUnknown::new(AudioQuality::VERY_HIGH),
            command_acks: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    PutStateRequest {
        member_type: EnumOrUnknown::new(MemberType::CONNECT_STATE),
        put_state_reason: EnumOrUnknown::new(PutStateReason::PLAYER_STATE_CHANGED),
        device: MessageField::some(Device {
            device_info: MessageField::some(info),
            player_state: MessageField::some(PlayerState { session_id: s.session_id(), ..Default::default() }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Now, as Spotify's clock has it (ms).
fn now_ms(s: &Session) -> i64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    t.as_millis() as i64 + 1000 * s.time_delta()
}

fn track(uri: &str, queued: bool) -> ProvidedTrack {
    ProvidedTrack { uri: uri.into(), provider: if queued { "queue" } else { "context" }.into(), ..Default::default() }
}

/// The background task: the dealer's pushes and commands in, the device's state out.
struct Task {
    s: Session,
    req: PutStateRequest,
    app: mpsc::Sender<Msg>,
    now: Now,
    ready: bool, // registered: the dealer gave its connection id and the device was put
    active_at: Option<Instant>, // when it became the device playing; None when it isn't
}

impl Task {
    async fn run(mut self, mut rx: tmpsc::UnboundedReceiver<Now>) {
        let s = self.s.clone();
        let d = s.dealer();
        let conn_id = |m: Message| {
            m.headers.get("Spotify-Connection-Id").cloned().ok_or_else(|| librespot_core::Error::failed_precondition("no connection id"))
        };
        let streams = (|| {
            Ok::<_, librespot_core::Error>((
                d.listen_for("hm://pusher/v1/connections/", conn_id)?,
                d.listen_for("hm://connect-state/v1/cluster", Message::from_raw::<ClusterUpdate>)?,
                d.listen_for("hm://connect-state/v1/connect/volume", Message::from_raw::<SetVolumeCommand>)?,
                d.handle_for("hm://connect-state/v1/player/command")?,
            ))
        })();
        let (mut conns, mut cluster, mut volume, mut commands) = match streams {
            Ok(s) => s,
            Err(e) => return log::error!("connect: {e}"),
        };
        // The dealer's url carries a login5 token. Starting it uses up its builder, so a failed
        // start can't be retried on this session: get the token first, retrying that.
        for attempt in 1.. {
            match s.login5().auth_token().await {
                Ok(_) => break,
                Err(e) if attempt < 6 => {
                    log::warn!("connect: login5 token, attempt {attempt}: {e}");
                    tokio::time::sleep(Duration::from_secs(attempt)).await;
                }
                Err(e) => return log::error!("connect: no login5 token: {e}"),
            }
            if rx.is_closed() {
                return;
            }
        }
        if let Err(e) = d.start().await {
            return log::error!("connect: starting the dealer: {e}");
        }
        let mut dirty = false;
        loop {
            tokio::select! {
                Some(id) = conns.next() => match id {
                    Ok(id) => {
                        self.s.set_connection_id(&id);
                        self.ready = true;
                        self.put(PutStateReason::NEW_DEVICE).await;
                        log::info!("connect: registered as {}", self.s.device_id());
                    }
                    Err(e) => log::warn!("connect: {e}"),
                },
                Some(c) = cluster.next() => match c {
                    Ok(c) => self.on_cluster(c).await,
                    Err(e) => log::warn!("connect: cluster update: {e}"),
                },
                Some(v) = volume.next() => match v {
                    Ok(v) => {
                        let v = v.volume.clamp(0, u16::MAX as i32) as u16;
                        self.now.vol = v;
                        let _ = self.app.send(Msg::Remote(Remote::Volume(v)));
                        dirty = true;
                    }
                    Err(e) => log::warn!("connect: volume: {e}"),
                },
                Some((req, reply)) = commands.next() => self.on_request(req, reply).await,
                now = rx.recv() => match now {
                    Some(now) => {
                        // playing here makes it the device playing (pausing the one that was)
                        if now.playing && self.active_at.is_none() {
                            self.active_at = Some(Instant::now());
                        }
                        dirty |= self.active_at.is_some() || now.vol != self.now.vol;
                        self.now = now;
                    }
                    None => break, // the app let go of it: a new session, or quitting
                },
                _ = tokio::time::sleep(SETTLE), if dirty => {
                    dirty = false;
                    self.put(PutStateReason::PLAYER_STATE_CHANGED).await;
                }
                else => break,
            }
        }
        d.close().await;
    }

    /// Fill in the state from `now` and send it.
    async fn put(&mut self, reason: PutStateReason) {
        if !self.ready {
            return;
        }
        let at = now_ms(&self.s);
        let n = &self.now;
        let active = self.active_at.is_some();
        self.req.put_state_reason = EnumOrUnknown::new(reason);
        self.req.is_active = active;
        self.req.client_side_timestamp = at as u64;
        self.req.started_playing_at = self.active_at.map_or(0, |t| (at - t.elapsed().as_millis() as i64) as u64);
        let dev = self.req.device.mut_or_insert_default();
        dev.device_info.mut_or_insert_default().volume = n.vol as u32;
        let p = dev.player_state.mut_or_insert_default();
        match (&n.track, active) {
            (Some(uri), true) => {
                let ctx = if n.context.is_empty() { uri.clone() } else { n.context.clone() };
                p.track = MessageField::some(track(uri, false));
                p.context_url = format!("context://{ctx}");
                p.context_uri = ctx;
                p.index = MessageField::some(ContextIndex::default());
                // the other apps want is_playing set while paused too, or play is greyed out
                p.is_playing = true;
                p.is_paused = !n.playing;
                p.is_buffering = !n.playing;
                p.playback_speed = if n.playing { 1. } else { 0. };
                p.position_as_of_timestamp = n.pos_ms as i64;
                p.position = n.pos_ms as i64;
                p.timestamp = at;
                p.duration = n.ms as i64;
                p.is_system_initiated = true;
                p.play_origin = MessageField::some(PlayOrigin::default());
                p.suppressions = MessageField::some(Suppressions::default());
                p.options = MessageField::some(ContextPlayerOptions {
                    shuffling_context: n.shuffle,
                    repeating_context: n.repeat != Repeat::Off,
                    repeating_track: n.repeat == Repeat::One,
                    ..Default::default()
                });
                let not = |why: &str| vec![why.to_string()];
                p.restrictions = MessageField::some(Restrictions {
                    disallow_resuming_reasons: if n.playing { not("not_paused") } else { vec![] },
                    disallow_pausing_reasons: if n.playing { vec![] } else { not("not_playing") },
                    ..Default::default()
                });
                p.next_tracks = n.next.iter().map(|(u, q)| track(u, *q)).collect();
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                n.next.iter().for_each(|(u, _)| u.hash(&mut h));
                p.queue_revision = h.finish().to_string();
            }
            _ => {
                let session_id = std::mem::take(&mut p.session_id);
                *p = PlayerState { session_id, ..Default::default() };
            }
        }
        if let Err(e) = self.s.spclient().put_connect_state_request(&self.req).await {
            log::warn!("connect: putting the state: {e}");
        }
    }

    /// Another device became the one playing: pause, and say this one is done.
    async fn on_cluster(&mut self, c: ClusterUpdate) {
        let Some(cl) = c.cluster.as_ref() else { return };
        let Some(since) = self.active_at else { return };
        if cl.active_device_id == self.s.device_id() || since.elapsed() < GRACE {
            return;
        }
        log::info!("connect: {} took over", cl.active_device_id);
        self.active_at = None;
        let _ = self.app.send(Msg::Remote(Remote::Inactive));
        if let Err(e) = self.s.spclient().put_connect_state_inactive(false).await {
            log::warn!("connect: going inactive: {e}");
        }
    }

    async fn on_request(&mut self, req: Request, reply: tmpsc::UnboundedSender<Reply>) {
        self.req.last_command_message_id = req.message_id;
        self.req.last_command_sent_by_device_id = req.sent_by_device_id.clone();
        log::debug!("connect: {} from {}", req.command, req.sent_by_device_id);
        let r = match req.command {
            Command::Transfer(t) => t.data.map(|t| self.transfer(t)),
            Command::Play(p) => {
                let pages = || p.context.pages.iter().flat_map(|pg| pg.tracks.iter());
                let skip = p.options.skip_to.clone().unwrap_or_default();
                let at_index = skip.track_index.and_then(|i| pages().nth(i as usize)).and_then(|t| t.uri.clone());
                let track = skip.track_uri.filter(|u| !u.is_empty()).or(at_index).or_else(|| pages().next().and_then(|t| t.uri.clone()));
                let context = p.context.uri.clone().filter(|u| !u.is_empty());
                let paused = p.options.initially_paused.unwrap_or(false);
                Some(self.take_over(Remote::Play { context, track, at: p.options.seek_to.unwrap_or(0) as u64, paused }))
            }
            Command::Pause(_) => Some(Remote::Pause),
            Command::Resume(_) => Some(Remote::Resume),
            Command::SeekTo(s) => Some(Remote::Seek(s.value as u64)),
            Command::SkipNext(_) => Some(Remote::Next),
            Command::SkipPrev(_) => Some(Remote::Prev),
            Command::SetShufflingContext(v) => Some(Remote::Shuffle(v.value)),
            Command::SetRepeatingContext(v) => Some(Remote::Repeat { context: Some(v.value), track: None }),
            Command::SetRepeatingTrack(v) => Some(Remote::Repeat { context: None, track: Some(v.value) }),
            Command::SetOptions(o) => {
                if let Some(s) = o.shuffling_context {
                    let _ = self.app.send(Msg::Remote(Remote::Shuffle(s)));
                }
                Some(Remote::Repeat { context: o.repeating_context, track: o.repeating_track })
            }
            Command::AddToQueue(a) => Some(Remote::Queue(a.track.uri)),
            Command::UpdateContext(_) => None, // a list changing: spot's own copy refreshes itself
            other => {
                log::info!("connect: not handled: {other}");
                let _ = reply.send(Reply::Failure);
                return;
            }
        };
        if let Some(r) = r {
            let _ = self.app.send(Msg::Remote(r));
        }
        let _ = reply.send(Reply::Success);
    }

    /// Playing on this device was asked for: it's the one playing from now, and the others are
    /// told so at once (the app's report follows once the song is on).
    fn take_over(&mut self, r: Remote) -> Remote {
        if let Remote::Play { track, at, paused, .. } = &r {
            self.now.track = track.clone();
            self.now.pos_ms = *at;
            self.now.playing = !paused;
        }
        if self.active_at.is_none() {
            self.active_at = Some(Instant::now());
        }
        r
    }

    /// Playing moved here from another device: what it was playing, where it had got to.
    fn transfer(&mut self, t: TransferState) -> Remote {
        let queued = t.queue.is_playing_queue.unwrap_or(false);
        let cur = if queued { t.queue.tracks.first() } else { t.playback.current_track.as_ref() };
        let track = cur.and_then(|c| c.uri.clone()).filter(|u| !u.is_empty());
        let context = t.current_session.context.uri.clone().filter(|u| !u.is_empty() && u != "-");
        let paused = t.playback.is_paused.unwrap_or(false);
        let mut at = t.playback.position_as_of_timestamp.unwrap_or(0) as i64;
        if !paused {
            at += now_ms(&self.s) - t.playback.timestamp.unwrap_or(now_ms(&self.s));
        }
        log::info!("connect: transfer of {track:?} from {context:?} at {at}ms");
        self.take_over(Remote::Play { context, track, at: at.max(0) as u64, paused })
    }
}

impl App {
    /// What the other Spotify apps are told is playing here.
    pub fn connect_now(&self) -> Now {
        let next = self.upnext.iter().map(|t| (t.uri.clone(), true));
        let list = self.queue.iter().flat_map(|q| q.upcoming()).map(|t| (t.uri.clone(), false));
        Now {
            track: self.now().map(|t| t.uri.clone()),
            context: self.queue.as_ref().filter(|_| self.queued.is_none()).and_then(|q| ctl::key_uri(&q.key)).unwrap_or_default(),
            playing: self.want_play && self.cur.is_some(),
            pos_ms: self.position(),
            ms: self.now().map_or(0, |t| t.ms),
            vol: self.vol,
            shuffle: self.shuffle,
            repeat: self.repeat,
            next: next.chain(list).take(NEXT).collect(),
        }
    }

    /// Start being a device on session `s` (replacing the one on the session before).
    pub fn start_connect(&mut self, s: Session) {
        self.connect = None;
        if self.settings.connect {
            let name = self.settings.device_name.clone();
            self.connect = Some(Connect::start(s, self.tx.clone(), name, self.connect_now()));
        }
    }

    pub fn report_connect(&mut self) {
        if self.connect.is_some() {
            let now = self.connect_now();
            self.connect.as_mut().expect("checked").report(now);
        }
    }

    pub fn on_remote(&mut self, r: Remote) {
        match r {
            Remote::Play { context, track, at, paused } => {
                // a list spot plays from that song; else that song on its own
                let list = context.filter(|c| self.target(c).is_ok() && !c.starts_with("spotify:track:"));
                let (uri, from) = match (list, track) {
                    (Some(c), t) => (c, t),
                    (None, Some(t)) => (t, None),
                    (None, None) => return,
                };
                log::info!("connect: play {uri} from {from:?} at {at}ms");
                let (reply, _) = mpsc::channel();
                self.load(vec![uri], ctl::Then::Play { from, shuffle: false, at: Some((at, !paused)) }, reply);
            }
            Remote::Pause | Remote::Inactive => {
                if self.want_play {
                    self.toggle();
                }
            }
            Remote::Resume => {
                if !self.want_play {
                    self.toggle();
                }
            }
            Remote::Seek(ms) => {
                if self.now().is_some() {
                    let len = self.now().map_or(0, |t| t.ms);
                    self.seek_to(ms.min(len.saturating_sub(1000)));
                }
            }
            Remote::Next => {
                if self.now().is_some() || !self.upnext.is_empty() {
                    self.skip_soon(1);
                }
            }
            Remote::Prev => {
                if self.now().is_some() {
                    self.prev();
                }
            }
            Remote::Volume(v) => {
                if v != self.vol {
                    self.set_volume(v as i32 - self.vol as i32);
                }
            }
            Remote::Shuffle(on) => {
                if on != self.shuffle {
                    self.toggle_shuffle();
                }
            }
            Remote::Repeat { context, track } => {
                self.repeat = match (track, context) {
                    (Some(true), _) => Repeat::One,
                    (_, Some(true)) => Repeat::All,
                    (Some(false), None) if self.repeat == Repeat::One => Repeat::Off,
                    (_, Some(false)) => Repeat::Off,
                    _ => self.repeat,
                };
            }
            Remote::Queue(uri) => {
                let uris = self.upnext.iter().map(|t| t.uri.clone()).chain([uri]).collect();
                let (reply, _) = mpsc::channel();
                if let Err((_, e)) = self.queue_cmd(uris, &reply) {
                    log::warn!("connect: queue: {e}");
                }
            }
        }
    }
}
