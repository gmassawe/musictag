//! Background native audio preview engine powered by `rodio` + `symphonia`.
//!
//! Keeps the `!Send` OS audio output stream isolated on a dedicated worker thread,
//! initializes audio hardware lazily on first play (zero overhead during silent tagging
//! or headless tests), and buffers GVFS/SMB files in memory so seeking is instant and
//! remote file handles are released immediately.

use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use musictag_core::FileId;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};

const MAX_IN_MEMORY_PREVIEW_BYTES: u64 = 32 * 1024 * 1024;
const WORKER_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Thread-safe snapshot of current audio preview playback state rendered by the GUI.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct PlaybackSnapshot {
    /// Currently loaded/playing track ID, if any.
    pub file_id: Option<FileId>,
    /// Whether audio is actively playing (not paused and not stopped).
    pub is_playing: bool,
    /// Whether audio is loaded and paused.
    pub is_paused: bool,
    /// Whether the worker thread is currently opening/buffering a track.
    pub is_loading: bool,
    /// Current playback offset in milliseconds.
    pub position_ms: u64,
    /// Track duration in milliseconds.
    pub duration_ms: u64,
    /// Output volume (`0.0..=1.0`).
    pub volume: f32,
    /// Whether output is muted.
    pub muted: bool,
    /// Last non-fatal playback error message (cleared on next play/stop).
    pub error: Option<String>,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            file_id: None,
            is_playing: false,
            is_paused: false,
            is_loading: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.85,
            muted: false,
            error: None,
        }
    }
}

impl PlaybackSnapshot {
    /// Returns `true` when the player is loading or actively playing (used to drive GUI ticks).
    pub fn needs_ticks(&self) -> bool {
        self.is_playing || self.is_loading
    }

    /// Returns `true` when a track is loaded (playing, paused, or loading).
    pub fn is_loaded(&self) -> bool {
        self.file_id.is_some() && (self.is_playing || self.is_paused || self.is_loading)
    }

    /// Effective gain applied to the `rodio::Sink`.
    fn effective_gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        }
    }
}

enum PlayerCommand {
    Play {
        file_id: FileId,
        path: PathBuf,
        duration_ms: u64,
    },
    TogglePause,
    Stop,
    Seek(Duration),
    SyncVolume,
    Shutdown,
}

/// Handle to MusicTag's lazy background audio preview player.
pub struct AudioPlayer {
    snapshot: Arc<Mutex<PlaybackSnapshot>>,
    tx: Option<Sender<PlayerCommand>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for AudioPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlayer {
    /// Creates an idle audio player handle (does not touch audio hardware until `play` is called).
    pub fn new() -> Self {
        Self {
            snapshot: Arc::new(Mutex::new(PlaybackSnapshot::default())),
            tx: None,
            worker: None,
        }
    }

    /// Returns a cloned snapshot of current playback state for the UI.
    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.snapshot.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Starts playing `path` (replacing any currently playing track).
    pub fn play(&mut self, file_id: FileId, path: PathBuf, duration_ms: u64) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.file_id = Some(file_id);
            snap.is_loading = true;
            snap.is_playing = false;
            snap.is_paused = false;
            snap.position_ms = 0;
            snap.duration_ms = duration_ms;
            snap.error = None;
        }
        self.ensure_worker();
        self.send(PlayerCommand::Play {
            file_id,
            path,
            duration_ms,
        });
    }

    /// Toggles pause/resume on the currently loaded track.
    pub fn toggle_pause(&mut self) {
        self.send(PlayerCommand::TogglePause);
    }

    /// Stops playback and releases the active sink.
    pub fn stop(&mut self) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.is_playing = false;
            snap.is_paused = false;
            snap.is_loading = false;
            snap.position_ms = 0;
            snap.error = None;
        }
        self.send(PlayerCommand::Stop);
    }

    /// Seeks the currently loaded track to `pos`.
    pub fn seek(&mut self, pos: Duration) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.position_ms = u64::try_from(pos.as_millis()).unwrap_or(u64::MAX);
        }
        self.send(PlayerCommand::Seek(pos));
    }

    /// Sets output volume (`0.0..=1.0`) and unmutes if volume > 0.
    pub fn set_volume(&mut self, volume: f32) {
        let clamped = volume.clamp(0.0, 1.0);
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.volume = clamped;
            if clamped > 0.0 {
                snap.muted = false;
            }
        }
        self.send(PlayerCommand::SyncVolume);
    }

    /// Toggles mute without losing the configured volume level.
    pub fn toggle_mute(&mut self) {
        if let Ok(mut snap) = self.snapshot.lock() {
            snap.muted = !snap.muted;
        }
        self.send(PlayerCommand::SyncVolume);
    }

    fn ensure_worker(&mut self) {
        if self.tx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let snap = Arc::clone(&self.snapshot);
        let handle = thread::Builder::new()
            .name("musictag-audio".to_owned())
            .spawn(move || audio_worker_loop(&rx, &snap))
            .ok();
        if handle.is_some() {
            self.tx = Some(tx);
            self.worker = handle;
        } else if let Ok(mut s) = self.snapshot.lock() {
            s.is_loading = false;
            s.error = Some("Could not start audio playback thread".to_owned());
        }
    }

    fn send(&self, cmd: PlayerCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(PlayerCommand::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct AudioContext {
    _stream: OutputStream,
    handle: OutputStreamHandle,
}

fn audio_worker_loop(rx: &mpsc::Receiver<PlayerCommand>, snapshot: &Arc<Mutex<PlaybackSnapshot>>) {
    let mut ctx: Option<AudioContext> = None;
    let mut active_sink: Option<Sink> = None;

    loop {
        match rx.recv_timeout(WORKER_POLL_INTERVAL) {
            Ok(PlayerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(sink) = active_sink.take() {
                    sink.stop();
                }
                break;
            }
            Ok(PlayerCommand::Play {
                file_id,
                path,
                duration_ms,
            }) => {
                active_sink = handle_play_command(
                    &mut ctx,
                    active_sink,
                    snapshot,
                    file_id,
                    &path,
                    duration_ms,
                );
            }
            Ok(PlayerCommand::TogglePause) => {
                if let Some(sink) = &active_sink {
                    if sink.is_paused() {
                        sink.play();
                        if let Ok(mut s) = snapshot.lock() {
                            s.is_playing = true;
                            s.is_paused = false;
                        }
                    } else {
                        sink.pause();
                        if let Ok(mut s) = snapshot.lock() {
                            s.is_playing = false;
                            s.is_paused = true;
                        }
                    }
                }
            }
            Ok(PlayerCommand::Stop) => {
                if let Some(sink) = active_sink.take() {
                    sink.stop();
                }
                if let Ok(mut s) = snapshot.lock() {
                    s.is_playing = false;
                    s.is_paused = false;
                    s.is_loading = false;
                    s.position_ms = 0;
                }
            }
            Ok(PlayerCommand::Seek(pos)) => {
                if let Some(sink) = &active_sink {
                    let _ = sink.try_seek(pos);
                }
            }
            Ok(PlayerCommand::SyncVolume) => {
                if let Some(sink) = &active_sink {
                    let gain = snapshot.lock().map_or(0.85, |s| s.effective_gain());
                    sink.set_volume(gain);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        // Update live playback position and detect natural end-of-track.
        if let Some(sink) = &active_sink {
            if sink.empty() {
                active_sink = None;
                if let Ok(mut s) = snapshot.lock() {
                    s.is_playing = false;
                    s.is_paused = false;
                    s.position_ms = 0;
                }
            } else if !sink.is_paused() {
                let pos_ms = u64::try_from(sink.get_pos().as_millis()).unwrap_or(u64::MAX);
                if let Ok(mut s) = snapshot.lock() {
                    s.position_ms = if s.duration_ms > 0 {
                        pos_ms.min(s.duration_ms)
                    } else {
                        pos_ms
                    };
                }
            }
        }
    }
}

fn handle_play_command(
    ctx: &mut Option<AudioContext>,
    prev_sink: Option<Sink>,
    snapshot: &Arc<Mutex<PlaybackSnapshot>>,
    file_id: FileId,
    path: &Path,
    duration_ms: u64,
) -> Option<Sink> {
    if let Some(sink) = prev_sink {
        sink.stop();
    }

    if ctx.is_none() {
        match OutputStream::try_default() {
            Ok((stream, handle)) => {
                *ctx = Some(AudioContext {
                    _stream: stream,
                    handle,
                });
            }
            Err(err) => {
                set_error(snapshot, format!("No audio output device available: {err}"));
                return None;
            }
        }
    }

    let audio_ctx = ctx.as_ref()?;
    let gain = snapshot.lock().map_or(0.85, |s| s.effective_gain());

    match load_and_start_sink(&audio_ctx.handle, path, gain) {
        Ok((sink, decoded_duration_ms)) => {
            let final_dur = decoded_duration_ms.unwrap_or(duration_ms);
            if let Ok(mut s) = snapshot.lock() {
                s.file_id = Some(file_id);
                s.is_loading = false;
                s.is_playing = true;
                s.is_paused = false;
                s.position_ms = 0;
                s.duration_ms = final_dur;
                s.error = None;
            }
            Some(sink)
        }
        Err(msg) => {
            set_error(snapshot, msg);
            None
        }
    }
}

fn load_and_start_sink(
    handle: &OutputStreamHandle,
    path: &Path,
    volume: f32,
) -> Result<(Sink, Option<u64>), String> {
    let sink = Sink::try_new(handle).map_err(|e| format!("Could not create audio sink: {e}"))?;
    sink.set_volume(volume);

    let file_size = fs::metadata(path).map_or(0, |m| m.len());
    let path_str = path.to_string_lossy();
    let is_remote = path_str.contains("/gvfs/") || path_str.contains("/.gvfs/");

    // Buffer remote SMB/GVFS files or <= 32 MiB tracks into RAM for instant, stutter-free
    // seeking and zero open file-handle locks during saves.
    let decoded_dur = if is_remote || (file_size > 0 && file_size <= MAX_IN_MEMORY_PREVIEW_BYTES) {
        let bytes = fs::read(path).map_err(|e| format!("Could not read audio file: {e}"))?;
        let source = Decoder::new(Cursor::new(bytes))
            .map_err(|e| format!("Unsupported audio format for preview: {e}"))?;
        let dur = source
            .total_duration()
            .and_then(|d| u64::try_from(d.as_millis()).ok());
        sink.append(source);
        dur
    } else {
        let file = File::open(path).map_err(|e| format!("Could not open audio file: {e}"))?;
        let source = Decoder::new(BufReader::with_capacity(128 * 1024, file))
            .map_err(|e| format!("Unsupported audio format for preview: {e}"))?;
        let dur = source
            .total_duration()
            .and_then(|d| u64::try_from(d.as_millis()).ok());
        sink.append(source);
        dur
    };

    sink.play();
    Ok((sink, decoded_dur))
}

fn set_error(snapshot: &Arc<Mutex<PlaybackSnapshot>>, msg: String) {
    if let Ok(mut s) = snapshot.lock() {
        s.is_loading = false;
        s.is_playing = false;
        s.is_paused = false;
        s.error = Some(msg);
    }
}

/// Formats milliseconds as `MM:SS` for the audio preview player.
pub fn format_time_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}
