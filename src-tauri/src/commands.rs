use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::State;
use v2t_core::ipc::{
    LogLine, PingResult, PingTarget, Request, Response, Status, TestResult, TrafficPolicy,
    TrafficReport,
};
use v2t_core::{parse_subscription, reuse_profile_ids, Profile, Settings};

use crate::daemon;
use crate::store::{set_autostart, Store};

pub type AppStore = Mutex<Store>;

#[derive(Serialize)]
pub struct AppState {
    profiles: Vec<Profile>,
    settings: Settings,
}

#[derive(Serialize)]
pub struct ImportReport {
    added: usize,
    errors: Vec<String>,
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .proxy(None)
        .build()
        .into()
}

fn expect_status(r: Response) -> Result<Status, String> {
    match r {
        Response::Status(s) => Ok(s),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub fn get_state(store: State<AppStore>) -> AppState {
    let store = store.lock().unwrap();
    AppState {
        profiles: store.profiles.clone(),
        settings: store.settings.clone(),
    }
}

#[tauri::command]
pub fn import_links(store: State<AppStore>, text: String) -> Result<ImportReport, String> {
    let (profiles, errors) = parse_subscription(&text, None);
    let mut store = store.lock().unwrap();
    let added = profiles.len();
    store.profiles.extend(profiles);
    store.save_profiles()?;
    Ok(ImportReport { added, errors })
}

/// Fetches a subscription and replaces all profiles previously imported from it.
#[tauri::command]
pub async fn import_subscription(
    store: State<'_, AppStore>,
    url: String,
) -> Result<ImportReport, String> {
    let url = url.trim().to_string();
    let fetch_url = url.clone();
    let body = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        http_agent()
            .get(&fetch_url)
            .header("User-Agent", "v2rayN/7.0 V2Tunnel/0.1")
            .call()
            .map_err(|e| format!("download failed: {e}"))?
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let (mut profiles, errors) = parse_subscription(&body, Some(&url));
    if profiles.is_empty() {
        return Err(match errors.first() {
            Some(e) => format!("no usable servers in subscription ({e})"),
            None => "no usable servers in subscription".into(),
        });
    }
    let mut store = store.lock().unwrap();
    let existing: Vec<Profile> = store
        .profiles
        .iter()
        .filter(|p| p.group.as_deref() == Some(url.as_str()))
        .cloned()
        .collect();
    profiles = reuse_profile_ids(&existing, profiles);
    store
        .profiles
        .retain(|p| p.group.as_deref() != Some(url.as_str()));
    let added = profiles.len();
    store.profiles.extend(profiles);
    store.save_profiles()?;
    Ok(ImportReport { added, errors })
}

#[tauri::command]
pub fn delete_profiles(store: State<AppStore>, ids: Vec<String>) -> Result<(), String> {
    let mut store = store.lock().unwrap();
    store.profiles.retain(|p| !ids.contains(&p.id));
    store.save_profiles()
}

#[tauri::command]
pub async fn save_settings(store: State<'_, AppStore>, settings: Settings) -> Result<(), String> {
    if let Some(up) = &settings.upstream_proxy {
        if up.host.trim().is_empty() || up.port == 0 {
            return Err("Proxy host and port are required".into());
        }
    }
    {
        let mut store = store.lock().unwrap();
        if store.settings.start_on_boot != settings.start_on_boot {
            set_autostart(settings.start_on_boot)?;
        }
        store.settings = settings.clone();
        store.save_settings()?;
    }
    // The daemon may be down. The next connect sends the same caps.
    let _ = push_traffic_policy(&settings).await;
    Ok(())
}

async fn push_traffic_policy(settings: &Settings) -> Result<(), String> {
    let policy = TrafficPolicy::from_settings(settings);
    match daemon::call(&Request::SetTrafficPolicy {
        limit_total: policy.limit_total,
        limit_up: policy.limit_up,
        limit_down: policy.limit_down,
        freeze: policy.freeze,
    })
    .await?
    {
        Response::Ok => Ok(()),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

pub async fn connect_profile(store: &AppStore, profile_id: &str) -> Result<Status, String> {
    let (profile, settings) = {
        let mut store = store.lock().unwrap();
        let profile = store
            .profile(profile_id)
            .cloned()
            .ok_or_else(|| "profile not found".to_string())?;
        store.settings.last_profile = Some(profile_id.to_string());
        store.save_settings()?;
        (profile, store.settings.clone())
    };
    // Surface config problems (e.g. QUIC + HTTP proxy) before touching the daemon.
    v2t_core::build_config(&profile, &settings, &Default::default()).map_err(|e| e.to_string())?;
    expect_status(
        daemon::call(&Request::Connect {
            profile: Box::new(profile),
            settings: Box::new(settings),
        })
        .await?,
    )
}

#[tauri::command]
pub async fn connect(store: State<'_, AppStore>, profile_id: String) -> Result<Status, String> {
    connect_profile(&store, &profile_id).await
}

#[tauri::command]
pub async fn disconnect() -> Result<Status, String> {
    expect_status(daemon::call(&Request::Disconnect).await?)
}

#[tauri::command]
pub async fn status() -> Result<Status, String> {
    expect_status(daemon::call(&Request::Status).await?)
}

#[tauri::command]
pub async fn logs(after: u64) -> Result<Vec<LogLine>, String> {
    match daemon::call(&Request::Logs { after }).await? {
        Response::Logs { lines } => Ok(lines),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub async fn ping_all(store: State<'_, AppStore>) -> Result<Vec<PingResult>, String> {
    let targets = store
        .lock()
        .unwrap()
        .profiles
        .iter()
        .map(|p| PingTarget {
            id: p.id.clone(),
            host: p.server.clone(),
            port: p.port,
        })
        .collect();
    match daemon::call(&Request::Ping { targets }).await? {
        Response::Ping { results } => Ok(results),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub async fn real_delay(
    store: State<'_, AppStore>,
    ids: Vec<String>,
) -> Result<Vec<TestResult>, String> {
    let (profiles, settings) = {
        let store = store.lock().unwrap();
        let profiles = store
            .profiles
            .iter()
            .filter(|p| ids.contains(&p.id))
            .cloned()
            .collect();
        (profiles, store.settings.clone())
    };
    match daemon::call(&Request::RealDelay {
        profiles,
        settings: Box::new(settings),
    })
    .await?
    {
        Response::Tests { results } => Ok(results),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub async fn speed_test(store: State<'_, AppStore>, id: String) -> Result<TestResult, String> {
    let (profile, settings) = {
        let store = store.lock().unwrap();
        let profile = store.profile(&id).cloned().ok_or("profile not found")?;
        (profile, store.settings.clone())
    };
    match daemon::call(&Request::SpeedTest {
        profile: Box::new(profile),
        settings: Box::new(settings),
    })
    .await?
    {
        Response::Tests { mut results } if !results.is_empty() => Ok(results.remove(0)),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

/// Session, all-time, and per-flow counters. Also pushes the saved caps so a
/// restarted daemon learns them before the next sample.
#[tauri::command]
pub async fn traffic(store: State<'_, AppStore>) -> Result<TrafficReport, String> {
    let settings = store.lock().unwrap().settings.clone();
    let _ = push_traffic_policy(&settings).await;
    match daemon::call(&Request::Traffic).await? {
        Response::Traffic(report) => Ok(report),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub async fn reset_traffic() -> Result<(), String> {
    match daemon::call(&Request::ResetTraffic).await? {
        Response::Ok => Ok(()),
        other => Err(format!("unexpected daemon reply: {other:?}")),
    }
}

#[tauri::command]
pub async fn public_ip() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        http_agent()
            .get("https://api.ipify.org")
            .call()
            .map_err(|e| e.to_string())?
            .body_mut()
            .read_to_string()
            .map(|s| s.trim().to_string())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
