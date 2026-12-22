use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::warn;

use crate::notifications::app_info;
use crate::security::detect_safe_raster_mime;

pub const MAX_THUMB_BYTES: usize = 5 * 1024 * 1024;
const GSMTC_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaControls {
    pub can_play: bool,
    pub can_pause: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaSession {
    pub id: String,
    pub app_id: String,
    pub app_name: String,
    pub color: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: String,
    pub is_current: bool,
    pub thumbnail: Option<String>,
    pub controls: MediaControls,
    pub audio_pid: Option<u32>,
    pub app_volume: Option<i32>,
    pub app_muted: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PublicVolume {
    pub level: Option<i32>,
    pub muted: bool,
    pub available: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AppAudioSession {
    pub pid: u32,
    pub process: String,
    pub level: i32,
    pub muted: bool,
}

#[derive(Debug, Clone)]
pub struct VolumeSnapshot {
    pub public: PublicVolume,
    pub app_sessions: Vec<AppAudioSession>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaState {
    pub count: usize,
    pub has_playing: bool,
    pub sessions: Vec<MediaSession>,
    pub volume: PublicVolume,
    pub updated_at: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ControlResult {
    pub ok: bool,
    pub method: &'static str,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VolumeResult {
    pub ok: bool,
    pub error: Option<String>,
}

fn clamp_level(level: i32) -> i32 {
    level.clamp(0, 100)
}

fn normalize_token(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn session_id(app_id: &str, index: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{app_id}:{index}").as_bytes());
    hex::encode(hasher.finalize())[..12].to_string()
}

fn short_hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())[..8].to_string()
}

fn now_epoch_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn attach_app_audio(sessions: &mut [MediaSession], app_audio: &[AppAudioSession]) {
    if sessions.is_empty() || app_audio.is_empty() {
        return;
    }
    for sess in sessions.iter_mut() {
        let app_id_tok = normalize_token(&sess.app_id);
        let app_name_tok = normalize_token(&sess.app_name);
        let matched = app_audio.iter().find(|audio| {
            let proc_name = audio.process.as_str();
            let stem = if proc_name.len() > 4 && proc_name[proc_name.len() - 4..].eq_ignore_ascii_case(".exe") {
                &proc_name[..proc_name.len() - 4]
            } else {
                proc_name
            };
            let proc_tok = normalize_token(stem);
            if proc_tok.is_empty() {
                return false;
            }
            proc_tok == app_name_tok
                || (proc_tok.len() >= 4
                    && (app_id_tok.contains(&proc_tok) || app_name_tok.contains(&proc_tok)))
                || (app_name_tok.len() >= 4 && proc_tok.contains(&app_name_tok))
        });
        if let Some(m) = matched {
            sess.audio_pid = Some(m.pid);
            sess.app_volume = Some(m.level);
            sess.app_muted = Some(m.muted);
        }
    }
}

#[cfg(windows)]
pub mod win {
    use super::*;
    use std::path::Path;

    use windows::core::{Interface, PWSTR};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::DataReader;
    use windows::Win32::Foundation::{CloseHandle, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_VOLUME_DOWN,
        VK_VOLUME_MUTE, VK_VOLUME_UP,
    };

    pub struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        pub fn init_mta() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let should_uninit = hr == S_OK || hr == S_FALSE;
            if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                warn!("CoInitializeEx falhou: {hr:?}");
            }
            Self { should_uninit }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn send_vk(vk: VIRTUAL_KEY) -> Result<(), String> {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: Default::default(),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            return Err("Falha ao enviar tecla virtual via SendInput".to_string());
        }
        Ok(())
    }

    fn get_default_device() -> Result<windows::Win32::Media::Audio::IMMDevice, String> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("IMMDeviceEnumerator: {e}"))?;
            enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))
        }
    }

    fn get_endpoint_volume() -> Result<IAudioEndpointVolume, String> {
        let device = get_default_device()?;
        unsafe {
            device
                .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                .map_err(|e| format!("IAudioEndpointVolume: {e}"))
        }
    }

    fn process_exe_name(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return String::new();
            };
            let mut buf = vec![0u16; 512];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || size == 0 {
                return String::new();
            }
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            Path::new(&full)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    }

    fn list_audio_sessions() -> Vec<AppAudioSession> {
        let mut out = Vec::new();
        let Ok(device) = get_default_device() else {
            return out;
        };
        let mgr: IAudioSessionManager2 = match unsafe { device.Activate(CLSCTX_ALL, None) } {
            Ok(m) => m,
            Err(_) => return out,
        };
        let enumerator = match unsafe { mgr.GetSessionEnumerator() } {
            Ok(e) => e,
            Err(_) => return out,
        };
        let count = unsafe { enumerator.GetCount().unwrap_or(0) };
        for idx in 0..count {
            let Ok(ctrl) = (unsafe { enumerator.GetSession(idx) }) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = (unsafe { ctrl2.GetProcessId() }) else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let Ok(sv) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let Ok(vol) = (unsafe { sv.GetMasterVolume() }) else {
                continue;
            };
            let muted = unsafe { sv.GetMute().map(|b| b.as_bool()).unwrap_or(false) };
            let process = process_exe_name(pid);
            out.push(AppAudioSession {
                pid,
                process,
                level: clamp_level((vol * 100.0).round() as i32),
                muted,
            });
        }
        out
    }

    pub fn get_volume() -> VolumeSnapshot {
        let _com = ComGuard::init_mta();
        match get_endpoint_volume() {
            Ok(ev) => {
                let level = unsafe { ev.GetMasterVolumeLevelScalar() }
                    .map(|v| clamp_level((v * 100.0).round() as i32))
                    .ok();
                let muted = unsafe { ev.GetMute().map(|b| b.as_bool()).unwrap_or(false) };
                let app_sessions = list_audio_sessions();
                VolumeSnapshot {
                    public: PublicVolume {
                        level,
                        muted,
                        available: level.is_some(),
                        error: None,
                    },
                    app_sessions,
                }
            }
            Err(err) => VolumeSnapshot {
                public: PublicVolume {
                    level: None,
                    muted: false,
                    available: false,
                    error: Some(err.chars().take(180).collect()),
                },
                app_sessions: Vec::new(),
            },
        }
    }

    pub fn set_volume(level: i32) -> VolumeResult {
        let _com = ComGuard::init_mta();
        let target = clamp_level(level);
        match get_endpoint_volume() {
            Ok(ev) => unsafe {
                if let Err(e) = ev.SetMasterVolumeLevelScalar(target as f32 / 100.0, std::ptr::null()) {
                    return VolumeResult {
                        ok: false,
                        error: Some(e.to_string().chars().take(180).collect()),
                    };
                }
                if target > 0 && ev.GetMute().map(|b| b.as_bool()).unwrap_or(false) {
                    let _ = ev.SetMute(false, std::ptr::null());
                }
                VolumeResult {
                    ok: true,
                    error: None,
                }
            },
            Err(err) => VolumeResult {
                ok: false,
                error: Some(err.chars().take(180).collect()),
            },
        }
    }

    pub fn step_volume(delta: i32) -> VolumeResult {
        let _com = ComGuard::init_mta();
        let delta = delta.clamp(-50, 50);
        if let Ok(ev) = get_endpoint_volume() {
            if let Ok(cur_f) = unsafe { ev.GetMasterVolumeLevelScalar() } {
                let cur = clamp_level((cur_f * 100.0).round() as i32);
                let target = clamp_level(cur + delta);
                let res = unsafe { ev.SetMasterVolumeLevelScalar(target as f32 / 100.0, std::ptr::null()) };
                if res.is_ok() {
                    if target > 0 && unsafe { ev.GetMute().map(|b| b.as_bool()).unwrap_or(false) } {
                        let _ = unsafe { ev.SetMute(false, std::ptr::null()) };
                    }
                    return VolumeResult {
                        ok: true,
                        error: None,
                    };
                }
            }
        }
        let vk = if delta >= 0 { VK_VOLUME_UP } else { VK_VOLUME_DOWN };
        let presses = (delta.abs() / 2).clamp(1, 10);
        for _ in 0..presses {
            if let Err(e) = send_vk(vk) {
                return VolumeResult {
                    ok: false,
                    error: Some(e),
                };
            }
        }
        VolumeResult {
            ok: true,
            error: None,
        }
    }

    pub fn toggle_mute() -> VolumeResult {
        let _com = ComGuard::init_mta();
        if let Ok(ev) = get_endpoint_volume() {
            if let Ok(cur) = unsafe { ev.GetMute() } {
                if unsafe { ev.SetMute(!cur.as_bool(), std::ptr::null()) }.is_ok() {
                    return VolumeResult {
                        ok: true,
                        error: None,
                    };
                }
            }
        }
        match send_vk(VK_VOLUME_MUTE) {
            Ok(()) => VolumeResult {
                ok: true,
                error: None,
            },
            Err(e) => VolumeResult {
                ok: false,
                error: Some(e),
            },
        }
    }

    fn with_app_audio_volumes<F>(pid: u32, mut f: F) -> VolumeResult
    where
        F: FnMut(&ISimpleAudioVolume) -> Result<(), String>,
    {
        let _com = ComGuard::init_mta();
        let device = match get_default_device() {
            Ok(d) => d,
            Err(err) => {
                return VolumeResult {
                    ok: false,
                    error: Some(err.chars().take(180).collect()),
                }
            }
        };
        let mgr: IAudioSessionManager2 = match unsafe { device.Activate(CLSCTX_ALL, None) } {
            Ok(m) => m,
            Err(e) => {
                return VolumeResult {
                    ok: false,
                    error: Some(e.to_string().chars().take(180).collect()),
                }
            }
        };
        let enumerator = match unsafe { mgr.GetSessionEnumerator() } {
            Ok(e) => e,
            Err(e) => {
                return VolumeResult {
                    ok: false,
                    error: Some(e.to_string().chars().take(180).collect()),
                }
            }
        };
        let count = unsafe { enumerator.GetCount().unwrap_or(0) };
        let mut found = false;
        for idx in 0..count {
            let Ok(ctrl) = (unsafe { enumerator.GetSession(idx) }) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(spid) = (unsafe { ctrl2.GetProcessId() }) else {
                continue;
            };
            if spid != pid {
                continue;
            }
            let Ok(sv) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            if let Err(err) = f(&sv) {
                return VolumeResult {
                    ok: false,
                    error: Some(err),
                };
            }
            found = true;
        }
        if !found {
            return VolumeResult {
                ok: false,
                error: Some("Sessao de audio do app nao encontrada".to_string()),
            };
        }
        VolumeResult {
            ok: true,
            error: None,
        }
    }

    pub fn set_app_volume(pid: u32, level: i32) -> VolumeResult {
        let target = clamp_level(level);
        with_app_audio_volumes(pid, |sv| unsafe {
            sv.SetMasterVolume(target as f32 / 100.0, std::ptr::null())
                .map_err(|e| e.to_string())?;
            if target > 0 && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false) {
                let _ = sv.SetMute(false, std::ptr::null());
            }
            Ok(())
        })
    }

    pub fn step_app_volume(pid: u32, delta: i32) -> VolumeResult {
        let delta = delta.clamp(-50, 50);
        with_app_audio_volumes(pid, |sv| unsafe {
            let cur_f = sv.GetMasterVolume().map_err(|e| e.to_string())?;
            let cur = clamp_level((cur_f * 100.0).round() as i32);
            let target = clamp_level(cur + delta);
            sv.SetMasterVolume(target as f32 / 100.0, std::ptr::null())
                .map_err(|e| e.to_string())?;
            if target > 0 && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false) {
                let _ = sv.SetMute(false, std::ptr::null());
            }
            Ok(())
        })
    }

    pub fn toggle_app_mute(pid: u32) -> VolumeResult {
        with_app_audio_volumes(pid, |sv| unsafe {
            let muted = sv.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            sv.SetMute(!muted, std::ptr::null())
                .map_err(|e| e.to_string())
        })
    }

    fn playback_status_name(status: GlobalSystemMediaTransportControlsSessionPlaybackStatus) -> &'static str {
        match status {
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed => "closed",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened => "opened",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Changing => "changing",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped => "stopped",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => "playing",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => "paused",
            _ => "stopped",
        }
    }

    fn read_thumbnail(
        thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
    ) -> Option<(Vec<u8>, String)> {
        let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > MAX_THUMB_BYTES as u64 {
            let _ = stream.Close();
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
        if loaded == 0 {
            let _ = reader.Close();
            let _ = stream.Close();
            return None;
        }
        let mut buf = vec![0u8; loaded as usize];
        let ok = reader.ReadBytes(&mut buf).is_ok();
        let _ = reader.Close();
        let _ = stream.Close();
        if !ok {
            return None;
        }
        let mime = detect_safe_raster_mime(&buf)?;
        Some((buf, mime.to_string()))
    }

    pub fn read_media_sessions_blocking(
    ) -> (Vec<MediaSession>, HashMap<String, (Vec<u8>, String)>, Option<String>) {
        let _com = ComGuard::init_mta();
        let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.join())
        {
            Ok(m) => m,
            Err(e) => {
                return (
                    Vec::new(),
                    HashMap::new(),
                    Some(format!(
                        "Sem acesso as sessoes de midia do Windows: {}",
                        e.to_string().chars().take(140).collect::<String>()
                    )),
                );
            }
        };

        let current_id = manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|h| h.to_string());

        let raw_sessions = match manager.GetSessions() {
            Ok(list) => list,
            Err(e) => {
                return (
                    Vec::new(),
                    HashMap::new(),
                    Some(e.to_string().chars().take(160).collect()),
                );
            }
        };

        let count = raw_sessions.Size().unwrap_or(0);
        let mut sessions = Vec::new();
        let mut thumbs = HashMap::new();

        for idx in 0..count {
            let Ok(session) = raw_sessions.GetAt(idx) else {
                continue;
            };
            let app_id = session
                .SourceAppUserModelId()
                .ok()
                .map(|h| h.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "media".to_string());
            let sid = session_id(&app_id, idx as usize);

            let props = session
                .TryGetMediaPropertiesAsync()
                .ok()
                .and_then(|op| op.join().ok());
            let pb = session.GetPlaybackInfo().ok();
            let status = pb
                .as_ref()
                .and_then(|p| p.PlaybackStatus().ok())
                .map(playback_status_name)
                .unwrap_or("stopped");
            let controls_obj = pb.as_ref().and_then(|p| p.Controls().ok());
            let info = app_info(&app_id);

            let mut thumb_url = None;
            if let Some(ref p) = props {
                if let Ok(thumb_ref) = p.Thumbnail() {
                    if let Some((raw_bytes, mime)) = read_thumbnail(&thumb_ref) {
                        let ver = short_hash(&raw_bytes);
                        thumbs.insert(sid.clone(), (raw_bytes, mime));
                        thumb_url = Some(format!("/api/media/thumb?id={sid}&v={ver}"));
                    }
                }
            }

            let title = props
                .as_ref()
                .and_then(|p| p.Title().ok())
                .map(|h| h.to_string().trim().to_string())
                .unwrap_or_default();
            let artist = props
                .as_ref()
                .and_then(|p| p.Artist().ok())
                .map(|h| h.to_string().trim().to_string())
                .unwrap_or_default();
            let album = props
                .as_ref()
                .and_then(|p| p.AlbumTitle().ok())
                .map(|h| h.to_string().trim().to_string())
                .unwrap_or_default();

            if title.is_empty() && artist.is_empty() && (status == "closed" || status == "stopped") {
                continue;
            }

            let controls = if let Some(c) = controls_obj {
                MediaControls {
                    can_play: c.IsPlayEnabled().unwrap_or(true),
                    can_pause: c.IsPauseEnabled().unwrap_or(true),
                    can_toggle: c.IsPlayPauseToggleEnabled().unwrap_or(true),
                    can_next: c.IsNextEnabled().unwrap_or(true),
                    can_previous: c.IsPreviousEnabled().unwrap_or(true),
                }
            } else {
                MediaControls {
                    can_play: true,
                    can_pause: true,
                    can_toggle: true,
                    can_next: true,
                    can_previous: true,
                }
            };

            let is_current = current_id.as_deref() == Some(app_id.as_str());
            sessions.push(MediaSession {
                id: sid,
                app_id,
                app_name: info.name.clone(),
                color: info.color,
                title: if title.is_empty() { info.name } else { title },
                artist,
                album,
                status: status.to_string(),
                is_current,
                thumbnail: thumb_url,
                controls,
                audio_pid: None,
                app_volume: None,
                app_muted: None,
            });
        }

        sessions.sort_by_key(|s| {
            (
                if s.status == "playing" { 0 } else { 1 },
                if s.is_current { 0 } else { 1 },
            )
        });

        (sessions, thumbs, None)
    }

    pub fn media_vk_fallback(action: MediaAction) -> ControlResult {
        let vk = match action {
            MediaAction::PlayPause | MediaAction::Play | MediaAction::Pause => VK_MEDIA_PLAY_PAUSE,
            MediaAction::Next => VK_MEDIA_NEXT_TRACK,
            MediaAction::Previous => VK_MEDIA_PREV_TRACK,
        };
        match send_vk(vk) {
            Ok(()) => ControlResult {
                ok: true,
                method: "hotkey",
                error: None,
            },
            Err(e) => ControlResult {
                ok: false,
                method: "hotkey",
                error: Some(e),
            },
        }
    }

    pub fn control_session_blocking(target_id: Option<&str>, action: MediaAction) -> ControlResult {
        let _com = ComGuard::init_mta();
        let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.join())
        {
            Ok(m) => m,
            Err(_) => return media_vk_fallback(action),
        };
        let raw_sessions = match manager.GetSessions() {
            Ok(list) => list,
            Err(_) => return media_vk_fallback(action),
        };
        let count = raw_sessions.Size().unwrap_or(0);
        let mut target = None;

        if let Some(tid) = target_id {
            for idx in 0..count {
                if let Ok(sess) = raw_sessions.GetAt(idx) {
                    let app_id = sess
                        .SourceAppUserModelId()
                        .ok()
                        .map(|h| h.to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "media".to_string());
                    if session_id(&app_id, idx as usize) == tid {
                        target = Some(sess);
                        break;
                    }
                }
            }
        }
        if target.is_none() {
            target = manager.GetCurrentSession().ok();
        }
        if target.is_none() && count > 0 {
            target = raw_sessions.GetAt(0).ok();
        }
        let Some(sess) = target else {
            return media_vk_fallback(action);
        };

        let ok = match action {
            MediaAction::PlayPause => sess.TryTogglePlayPauseAsync().and_then(|op| op.join()),
            MediaAction::Play => sess.TryPlayAsync().and_then(|op| op.join()),
            MediaAction::Pause => sess.TryPauseAsync().and_then(|op| op.join()),
            MediaAction::Next => sess.TrySkipNextAsync().and_then(|op| op.join()),
            MediaAction::Previous => sess.TrySkipPreviousAsync().and_then(|op| op.join()),
        }
        .unwrap_or(false);

        if ok {
            ControlResult {
                ok: true,
                method: "gsmtc",
                error: None,
            }
        } else {
            media_vk_fallback(action)
        }
    }
}

#[cfg(windows)]
pub fn get_volume() -> VolumeSnapshot {
    win::get_volume()
}
#[cfg(not(windows))]
pub fn get_volume() -> VolumeSnapshot {
    VolumeSnapshot {
        public: PublicVolume {
            level: None,
            muted: false,
            available: false,
            error: Some("Controle de volume disponivel apenas no Windows".to_string()),
        },
        app_sessions: Vec::new(),
    }
}

#[cfg(windows)]
pub fn set_volume(level: i32) -> VolumeResult {
    win::set_volume(level)
}
#[cfg(not(windows))]
pub fn set_volume(_level: i32) -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

#[cfg(windows)]
pub fn step_volume(delta: i32) -> VolumeResult {
    win::step_volume(delta)
}
#[cfg(not(windows))]
pub fn step_volume(_delta: i32) -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

#[cfg(windows)]
pub fn toggle_mute() -> VolumeResult {
    win::toggle_mute()
}
#[cfg(not(windows))]
pub fn toggle_mute() -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

#[cfg(windows)]
pub fn set_app_volume(pid: u32, level: i32) -> VolumeResult {
    win::set_app_volume(pid, level)
}
#[cfg(not(windows))]
pub fn set_app_volume(_pid: u32, _level: i32) -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

#[cfg(windows)]
pub fn step_app_volume(pid: u32, delta: i32) -> VolumeResult {
    win::step_app_volume(pid, delta)
}
#[cfg(not(windows))]
pub fn step_app_volume(_pid: u32, _delta: i32) -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

#[cfg(windows)]
pub fn toggle_app_mute(pid: u32) -> VolumeResult {
    win::toggle_app_mute(pid)
}
#[cfg(not(windows))]
pub fn toggle_app_mute(_pid: u32) -> VolumeResult {
    VolumeResult {
        ok: false,
        error: Some("Nao suportado neste sistema".to_string()),
    }
}

pub async fn read_media_sessions(
) -> (Vec<MediaSession>, HashMap<String, (Vec<u8>, String)>, Option<String>) {
    #[cfg(windows)]
    {
        let task = tokio::task::spawn_blocking(win::read_media_sessions_blocking);
        match tokio::time::timeout(GSMTC_TIMEOUT, task).await {
            Ok(Ok(res)) => res,
            Ok(Err(e)) => (
                Vec::new(),
                HashMap::new(),
                Some(format!("Erro na leitura de midia: {e}")),
            ),
            Err(_) => (
                Vec::new(),
                HashMap::new(),
                Some("Tempo esgotado ao consultar sessoes de midia do Windows".to_string()),
            ),
        }
    }
    #[cfg(not(windows))]
    {
        (
            Vec::new(),
            HashMap::new(),
            Some("WinRT Media Control disponivel apenas no Windows".to_string()),
        )
    }
}

pub async fn control_session(target_id: Option<String>, action: MediaAction) -> ControlResult {
    #[cfg(windows)]
    {
        let task = tokio::task::spawn_blocking(move || {
            win::control_session_blocking(target_id.as_deref(), action)
        });
        match tokio::time::timeout(GSMTC_TIMEOUT, task).await {
            Ok(Ok(res)) => res,
            Ok(Err(e)) => ControlResult {
                ok: false,
                method: "none",
                error: Some(format!("Erro ao controlar midia: {e}")),
            },
            Err(_) => {
                let fallback = tokio::task::spawn_blocking(move || win::media_vk_fallback(action)).await;
                fallback.unwrap_or(ControlResult {
                    ok: false,
                    method: "none",
                    error: Some("Timeout ao controlar midia".to_string()),
                })
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (target_id, action);
        ControlResult {
            ok: false,
            method: "none",
            error: Some("Nao suportado neste sistema".to_string()),
        }
    }
}

struct MediaInner {
    sessions: Vec<MediaSession>,
    thumbs: HashMap<String, (Vec<u8>, String)>,
    volume: PublicVolume,
    fingerprint: Option<String>,
    updated_at: Option<f64>,
    error: Option<String>,
}

pub struct MediaStore {
    inner: RwLock<MediaInner>,
}

impl Default for MediaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaStore {
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(MediaInner {
                sessions: Vec::new(),
                thumbs: HashMap::new(),
                volume: PublicVolume::default(),
                fingerprint: None,
                updated_at: None,
                error: None,
            }),
        }
    }

    pub async fn refresh(&self, force: bool) -> bool {
        let (media_res, vol_res) = tokio::join!(
            read_media_sessions(),
            tokio::task::spawn_blocking(get_volume),
        );
        let (mut sessions, thumbs, media_error) = media_res;
        let vol_snapshot = vol_res.unwrap_or_else(|_| VolumeSnapshot {
            public: PublicVolume {
                level: None,
                muted: false,
                available: false,
                error: Some("Falha ao consultar volume".to_string()),
            },
            app_sessions: Vec::new(),
        });

        attach_app_audio(&mut sessions, &vol_snapshot.app_sessions);

        let fp_payload = serde_json::to_vec(&(&sessions, &vol_snapshot.public, &media_error))
            .unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(&fp_payload);
        let fp = hex::encode(hasher.finalize());

        let mut inner = self.inner.write().unwrap();
        if !force && inner.fingerprint.as_deref() == Some(fp.as_str()) {
            return false;
        }
        inner.sessions = sessions;
        inner.thumbs = thumbs;
        inner.volume = vol_snapshot.public;
        inner.fingerprint = Some(fp);
        inner.updated_at = Some(now_epoch_secs());
        inner.error = media_error;
        true
    }

    pub fn public_state(&self) -> MediaState {
        let inner = self.inner.read().unwrap();
        MediaState {
            count: inner.sessions.len(),
            has_playing: inner.sessions.iter().any(|s| s.status == "playing"),
            sessions: inner.sessions.clone(),
            volume: inner.volume.clone(),
            updated_at: inner.updated_at,
            error: inner.error.clone(),
        }
    }

    pub fn get_thumbnail(&self, session_id: &str) -> Option<(Vec<u8>, String)> {
        let inner = self.inner.read().unwrap();
        inner.thumbs.get(session_id).cloned()
    }
}
