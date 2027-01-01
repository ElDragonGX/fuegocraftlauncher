// Oculta la consola en Windows cuando se compila en modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cloud;

use crust_core::authenticator::{Account, AccountMeta, AccountType, AccountProfile, Authenticator};
use crust_core::foundation::events::Event;
use crust_core::launcher::{
    Launch, LaunchOptions, LoaderKind, LoaderOptions, MemoryOptions, JavaOptions,
};
use crust_core::network::{DownloadItem, Downloader, HttpClient};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};

const SERVER_HOST: &str = "fuegocraft-proxy.g4f.gg";
const SERVER_PORT: u16 = 25565;
const GAME_VERSION: &str = "26.3";
const FABRIC_BUILD: &str = "0.20.1";
const FABRIC_API_VERSION: &str = "0.170.0+26.3";
const FABRIC_API_URL: &str =
    "https://maven.fabricmc.net/net/fabricmc/fabric-api/fabric-api/0.170.0+26.3/fabric-api-0.170.0+26.3.jar";
const MOD_JAR_URL: &str = "";

const LINKS: [(&str, &str); 6] = [
    ("licencia", "https://fuegocraft.tip4serv.com/#licencia"),
    ("discord", "https://discord.gg/xZRpnuqjbs"),
    ("tienda", "https://fuegocraft.tip4serv.com"),
    ("youtube", "https://www.youtube.com/@FuegoCraftNetwork"),
    ("tiktok", "https://www.tiktok.com/@fuegocraftnetworkoficial"),
    ("web", "https://fuegocraftlauncher.netlify.app"),
];

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    ram_mb: u32,
    profile: String,
    close_on_play: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ram_mb: 0,
            profile: "rendimiento".into(),
            close_on_play: false,
        }
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn account_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("account.json"))
}

fn load_settings(app: &AppHandle) -> Settings {
    settings_path(app)
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn load_account(app: &AppHandle) -> Option<Account> {
    account_path(app)
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
}

fn save_account(app: &AppHandle, account: &Account) -> Result<(), String> {
    let path = account_path(app).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(account).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn total_ram_mb() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(8192)
}

#[cfg(target_os = "macos")]
fn total_ram_mb() -> u64 {
    Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|b| b / 1_048_576)
        .unwrap_or(8192)
}

#[cfg(target_os = "windows")]
fn total_ram_mb() -> u64 {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    unsafe {
        let mut s: MemoryStatusEx = std::mem::zeroed();
        s.length = std::mem::size_of::<MemoryStatusEx>() as u32;

        if GlobalMemoryStatusEx(&mut s) != 0 {
            s.total_phys / 1_048_576
        } else {
            8192
        }
    }
}

fn recommended_ram_mb(total: u64) -> u32 {
    let r = (total / 4).clamp(2048, 6144);
    ((r / 512) * 512) as u32
}

#[derive(Serialize)]
struct Status {
    online: u32,
    max: u32,
    version: String,
    ms: u64,
}

fn write_varint(buf: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;

        if v != 0 {
            b |= 0x80;
        }

        buf.push(b);

        if v == 0 {
            break;
        }
    }
}

fn read_varint(s: &mut impl Read) -> std::io::Result<u32> {
    let mut result = 0u32;

    for i in 0..5 {
        let mut byte = [0u8; 1];
        s.read_exact(&mut byte)?;

        result |= ((byte[0] & 0x7F) as u32) << (7 * i);

        if byte[0] & 0x80 == 0 {
            return Ok(result);
        }
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "VarInt demasiado largo",
    ))
}

fn send_packet(s: &mut TcpStream, data: &[u8]) -> Result<(), String> {
    let mut frame = Vec::with_capacity(data.len() + 5);
    write_varint(&mut frame, data.len() as u32);
    frame.extend_from_slice(data);
    s.write_all(&frame).map_err(|e| e.to_string())
}

fn ping(host: &str, port: u16) -> Result<Status, String> {
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS: {e}"))?
        .next()
        .ok_or("El servidor no tiene dirección")?;

    let timeout = Duration::from_secs(3);

    let mut s = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| e.to_string())?;

    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(timeout)).ok();
    s.set_nodelay(true).ok();

    let mut hs = Vec::new();

    write_varint(&mut hs, 0x00);
    write_varint(&mut hs, 767);
    write_varint(&mut hs, host.len() as u32);
    hs.extend_from_slice(host.as_bytes());
    hs.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut hs, 1);

    send_packet(&mut s, &hs)?;

    let t0 = Instant::now();

    send_packet(&mut s, &[0x00])?;

    let _frame_len = read_varint(&mut s).map_err(|e| e.to_string())?;
    let id = read_varint(&mut s).map_err(|e| e.to_string())?;

    if id != 0 {
        return Err("Respuesta inesperada del servidor".into());
    }

    let json_len = read_varint(&mut s).map_err(|e| e.to_string())? as usize;

    if json_len == 0 || json_len > 1_000_000 {
        return Err("Respuesta de tamaño inválido".into());
    }

    let mut buf = vec![0u8; json_len];
    s.read_exact(&mut buf).map_err(|e| e.to_string())?;

    let ms = t0.elapsed().as_millis() as u64;

    let v: serde_json::Value =
        serde_json::from_slice(&buf).map_err(|e| e.to_string())?;

    Ok(Status {
        online: v["players"]["online"].as_u64().unwrap_or(0) as u32,
        max: v["players"]["max"].as_u64().unwrap_or(0) as u32,
        version: v["version"]["name"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        ms,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitInfo {
    settings: Settings,
    total_ram_mb: u64,
    recommended_ram_mb: u32,
    version: &'static str,
    game_version: &'static str,
    data_dir: String,
}

fn lock_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("game.lock"))
}

fn minecraft_process_running(app: &AppHandle) -> bool {
    if let Ok(p) = lock_path(app) {
        if p.exists() {
            return true;
        }
    }
    false
}

#[tauri::command]
fn init(app: AppHandle) -> InitInfo {
    let total = total_ram_mb();

    // Restaurar sesiÃ³n guardada si existe
    if let Some(account) = load_account(&app) {
        if let Some(state) = app.try_state::<Arc<AppState>>() {
            let _ = *state.account.lock().map_err(|e| e.to_string()).unwrap() = Some(account);
        }
    }

    // Si hay un juego activo (archivo de bloqueo), marcar como jugando
    if minecraft_process_running(&app) {
        if let Some(state) = app.try_state::<Arc<AppState>>() {
            let _ = *state.playing.lock().map_err(|e| e.to_string()).unwrap() = true;
        }
    }

    InitInfo {
        settings: load_settings(&app),
        total_ram_mb: total,
        recommended_ram_mb: recommended_ram_mb(total),
        version: env!("CARGO_PKG_VERSION"),
        game_version: GAME_VERSION,
        data_dir: app
            .path()
            .app_data_dir()
            .map(|p| p.join("game").to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[tauri::command]
fn save_settings(app: AppHandle, mut settings: Settings) -> Result<(), String> {
    if settings.ram_mb != 0 {
        settings.ram_mb = settings.ram_mb.clamp(1024, total_ram_mb() as u32);
    }

    if settings.profile != "rendimiento" && settings.profile != "vanilla" {
        settings.profile = "rendimiento".into();
    }

    let path = settings_path(&app)?;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }

    let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;

    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

#[tauri::command]
async fn server_status() -> Result<Status, String> {
    tauri::async_runtime::spawn_blocking(|| ping(SERVER_HOST, SERVER_PORT))
        .await
        .map_err(|e| e.to_string())?
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };

    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_link(key: String) -> Result<(), String> {
    let url = LINKS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, u)| *u)
        .ok_or("Enlace desconocido")?;

    open_url(url)
}

#[tauri::command]
fn open_creator_url(url: String) -> Result<(), String> {
    const OK: [&str; 3] = [
        "https://www.youtube.com/",
        "https://youtu.be/",
        "https://www.twitch.tv/",
    ];

    let limpia = !url
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>'));

    if url.len() > 300 || !limpia || !OK.iter().any(|p| url.starts_with(p)) {
        return Err("URL no permitida".into());
    }

    open_url(&url)
}

// Abre en el navegador la página de autorización de Google o Twitch para vincular una cuenta.
// Solo acepta esas dos direcciones exactas (la URL la genera el Worker, nunca el usuario).
#[tauri::command]
fn open_auth_url(url: String) -> Result<(), String> {
    const OK: [&str; 2] = [
        "https://accounts.google.com/o/oauth2/v2/auth?",
        "https://id.twitch.tv/oauth2/authorize?",
    ];

    let limpia = !url
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>'));

    if url.len() > 2000 || !limpia || !OK.iter().any(|p| url.starts_with(p)) {
        return Err("URL no permitida".into());
    }

    open_url(&url)
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;

    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .blocking_pick_folder()
            .map(|p| p.to_string())
    })
    .await
    .ok()
    .flatten()
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct LaunchProgress {
    running: bool,
    done: bool,
    step: String,
    percent: u32,
    error: Option<String>,
}

impl Default for LaunchProgress {
    fn default() -> Self {
        Self {
            running: false,
            done: false,
            step: "Listo".into(),
            percent: 0,
            error: None,
        }
    }
}

struct AppState {
    account: Mutex<Option<Account>>,
    progress: Mutex<LaunchProgress>,
    playing: Mutex<bool>,
}

impl AppState {
    fn new() -> Self {
        Self {
            account: Mutex::new(None),
            progress: Mutex::new(LaunchProgress::default()),
            playing: Mutex::new(false),
        }
    }
}

fn set_progress(state: &Arc<AppState>, step: String, percent: u32) {
    if let Ok(mut p) = state.progress.lock() {
        p.step = step;
        p.percent = percent.clamp(0, 100);
    }
}

async fn install_mods(
    app: &AppHandle,
    state: &Arc<AppState>,
    mods: &Path,
) -> Result<(), String> {
    let http = HttpClient::new().map_err(|e| e.to_string())?;
    let mut items: Vec<DownloadItem> = vec![DownloadItem {
        url: FABRIC_API_URL.to_owned(),
        path: mods.join(format!("fabric-api-{FABRIC_API_VERSION}.jar")),
        sha1: None,
        size: None,
        executable: false,
        label: "Fabric API".into(),
    }];

    let bundled = app
        .path()
        .resource_dir()
        .map(|r| r.join("mod").join("fuegocraftlauncher.jar"))
        .unwrap_or_default();

    if bundled.is_file() {
        std::fs::copy(&bundled, mods.join("fuegocraftlauncher.jar"))
            .map_err(|e| format!("No se pudo copiar el mod: {e}"))?;
        set_progress(state, "Instalando mod FuegoCraft".into(), 98);
    } else if !MOD_JAR_URL.is_empty() {
        items.push(DownloadItem {
            url: MOD_JAR_URL.to_owned(),
            path: mods.join("fuegocraftlauncher.jar"),
            sha1: None,
            size: None,
            executable: false,
            label: "Mod FuegoCraft".into(),
        });
    }

    let state = Arc::clone(state);
    Downloader::new(http, 8)
        .download_all(
            items,
            Arc::new(move |p: &crust_core::network::Progress| {
                let pct = if p.total > 0 {
                    ((p.downloaded as f64 / p.total as f64) * 100.0) as u32
                } else {
                    0
                };
                set_progress(&state, format!("Descargando {}", p.label), pct);
            }),
        )
        .await
        .map_err(|e| format!("Error descargando mods: {e}"))?;
    Ok(())
}

fn offline_account(name: &str) -> Account {
    let name = if name.trim().is_empty() { "Jugador" } else { name.trim() };
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    let h = hasher.finish();
    let id = format!("{:016x}{:016x}", h, h);
    Account {
        access_token: id.clone(),
        client_token: id.clone(),
        uuid: id,
        name: name.to_owned(),
        refresh_token: None,
        user_properties: "{}".to_owned(),
        meta: AccountMeta::offline(AccountType::Mojang, false),
        xbox_account: None,
        profile: AccountProfile::default(),
        client_id: None,
        user_info: None,
    }
}

fn write_skin(root: &Path, skin_name: &str, data: &Option<String>) -> Result<(), String> {
    let dir = root.join("skins");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("{}.png", skin_name.replace('/', "_")));
    match data {
        Some(d) if d.starts_with("data:image/png;base64,") => {
            let b64 = &d["data:image/png;base64,".len()..];
            let bytes = base64_decode(b64)?;
            std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        }
        _ => {}
    }
    Ok(())
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for c in input.bytes() {
        if c == b'=' { break; }
        let v = CHARS.iter().position(|&x| x == c).ok_or("base64 decode error")? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    Ok(out)
}

async fn run_game(app: &AppHandle, state: Arc<AppState>, version: String, offline_name: String, offline: bool, skin: Option<String>, skin_name: String) -> Result<(), String> {
    let settings = load_settings(app);
    let root = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("game");

    let account = if offline {
        offline_account(&offline_name)
    } else {
        state
            .account
            .lock()
            .map_err(|e| e.to_string())?
            .clone()
            .unwrap_or_else(|| offline_account(&offline_name))
    };

    set_progress(&state, "Preparando Minecraft".into(), 2);

    // Crear archivo de bloqueo para evitar lanzamientos dobles
    if let Ok(p) = lock_path(app) {
        let _ = std::fs::write(&p, "");
    }

    let online = ping(SERVER_HOST, SERVER_PORT).is_ok();
    if !online {
        set_progress(&state, "Sin conexión. Usando archivos locales...".into(), 5);
    }

    let mods = root.join("mods");
    std::fs::create_dir_all(&mods).map_err(|e| e.to_string())?;
    if online {
        install_mods(app, &state, &mods).await?;
    } else {
        // Si no hay internet, verificar que el mod ya esté instalado
        if !mods.join("fuegocraftlauncher.jar").exists() {
            return Err("Sin conexión y el mod no está instalado. Conéctate a internet para descargar.".into());
        }
    }

    let ram = if settings.ram_mb > 0 {
        settings.ram_mb
    } else {
        recommended_ram_mb(total_ram_mb())
    }
    .clamp(2048, 12288);

    write_skin(&root, &skin_name, &skin)?;

    let mut options = LaunchOptions::new(root.clone(), version);
    options.loader = LoaderOptions {
        path: "./loader".into(),
        kind: Some(LoaderKind::Fabric),
        build: FABRIC_BUILD.into(),
        enable: true,
    };
    options.memory = MemoryOptions {
        min: format!("{ram}M"),
        max: format!("{ram}M"),
    };
    options.java = JavaOptions {
        version: Some("25".into()),
        ..Default::default()
    };
    options.verify = false;
    options.detached = true;
    options.download_concurrency = 8;

    let events = {
        let state = Arc::clone(&state);
        Arc::new(move |event: Event| match event {
            Event::Progress {
                downloaded,
                total,
                element,
            } => {
                let pct = if total > 0 {
                    ((downloaded as f64 / total as f64) * 85.0) as u32
                } else {
                    0
                };
                set_progress(&state, element, pct);
            }
            Event::Check {
                checked,
                total,
                element,
            } => {
                let pct = if total > 0 {
                    20 + ((checked as f64 / total as f64) * 55.0) as u32
                } else {
                    20
                };
                set_progress(&state, element, pct);
            }
            Event::Extract(ref s) => set_progress(&state, format!("Extrayendo {s}"), 90),
            Event::Patch(ref s) => set_progress(&state, format!("Aplicando parche {s}"), 92),
            Event::Error(ref s) => set_progress(&state, format!("Error: {s}"), 0),
            _ => {}
        })
    };

    set_progress(&state, "Descargando y preparando Minecraft".into(), 5);
    let launch = Launch::new(options, account)
        .map_err(|e| e.to_string())?
        .with_events(events);
    let mut child = launch.run().await.map_err(|e| {
        let _ = state.playing.lock().map(|mut p| *p = false);
        let _ = std::fs::remove_file(lock_path(app).unwrap_or_default());
        e.to_string()
    })?;
    set_progress(&state, "Juego abierto".into(), 100);
    let state2 = Arc::clone(&state);
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let mut discord = DiscordIpcClient::new("1587234295246880790").ok();
        if let Some(c) = discord.as_mut() {
            let _ = c.connect();
            let _ = c.set_activity(activity::Activity::new().state("Jugando").details("FuegoCraft Network"));
        }
        let _ = child.wait();
        if let Some(c) = discord.as_mut() {
            let _ = c.close();
        }
        let _ = state2.playing.lock().map(|mut p| *p = false);
        let _ = std::fs::remove_file(lock_path(&app_clone).unwrap_or_default());
    });
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchArgs {
    version: String,
    profile: String,
    offline_name: String,
    offline: bool,
    skin: Option<String>,
    skin_name: String,
}

#[tauri::command]
async fn launch(app: AppHandle, args: LaunchArgs) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>().inner().clone();

    {
        let mut p = state.progress.lock().map_err(|e| e.to_string())?;
        if p.running {
            return Err("Ya hay una partida en marcha".into());
        }
        if *state.playing.lock().map_err(|e| e.to_string())? {
            return Err("Ya hay una partida en marcha (Jugando)".into());
        }
        if args.offline || state.account.lock().map_err(|e| e.to_string())?.is_none() {
            let _ = *state.account.lock().map_err(|e| e.to_string()).unwrap() = Some(offline_account(&args.offline_name));
        }
        *state.playing.lock().map_err(|e| e.to_string())? = true;
        p.running = true;
        p.done = false;
        p.error = None;
        p.percent = 0;
        p.step = "Preparando".into();
    }

    tauri::async_runtime::spawn(async move {
        let result = run_game(&app, Arc::clone(&state), args.version, args.offline_name, args.offline, args.skin, args.skin_name).await;
        let _ = state.playing.lock().map(|mut p| *p = false);
        let mut p = state.progress.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(()) => {
                p.running = false;
                p.done = true;
                p.step = "Juego abierto".into();
                p.percent = 100;
            }
            Err(e) => {
                p.running = false;
                p.done = true;
                p.step = "Error".into();
                p.error = Some(e);
            }
        }
    });

    Ok(())
}

// ---------- MICROSOFT / MINECRAFT PREMIUM ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MsAccount {
    name: String,
    uuid: String,
}

#[tauri::command]
fn launch_status(app: AppHandle) -> LaunchProgress {
    app.state::<Arc<AppState>>()
        .inner()
        .progress
        .lock()
        .map(|p| p.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn is_playing(app: AppHandle) -> bool {
    app.state::<Arc<AppState>>()
        .inner()
        .playing
        .lock()
        .map(|p| *p)
        .unwrap_or(false)
}

#[tauri::command]
fn is_version_installed(app: AppHandle, version: String) -> bool {
    let root = match app.path().app_data_dir() {
        Ok(dir) => dir.join("game"),
        Err(_) => return false,
    };
    // Check if the version directory exists with the jar
    let version_dir = root.join("versions").join(&version);
    if version_dir.exists() {
        return true;
    }
    // Alternative: check if mods directory exists (game was at least partially installed)
    let mods = root.join("mods");
    if mods.exists() && mods.join("fuegocraftlauncher.jar").exists() {
        return true;
    }
    false
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountStatus {
    logged_in: bool,
    name: Option<String>,
    uuid: Option<String>,
}

#[tauri::command]
fn account_status(app: AppHandle) -> AccountStatus {
    let state = app.state::<Arc<AppState>>();
    if let Ok(account_lock) = state.account.lock() {
        if let Some(account) = account_lock.as_ref() {
            return AccountStatus {
                logged_in: true,
                name: Some(account.name.clone()),
                uuid: Some(account.uuid.clone()),
            };
        }
    }
    AccountStatus {
        logged_in: false,
        name: None,
        uuid: None,
    }
}

#[tauri::command]
async fn ms_login(app: AppHandle) -> Result<MsAccount, String> {
    let auth = Authenticator::new().map_err(|e| e.to_string())?;

    let flow = auth
        .device_code()
        .await
        .map_err(|e| e.to_string())?;

    // Abre la página oficial de Microsoft con el código incluido.
    let verification_url = flow.verification_uri_complete();
    open_url(&verification_url)?;

    // Espera hasta que el usuario termine de iniciar sesión.
    let account = flow.wait().await.map_err(|e| e.to_string())?;

    let name = account.name.clone();
    let uuid = account.uuid.clone();

    if let Some(state) = app.try_state::<Arc<AppState>>() {
        *state.account.lock().map_err(|e| e.to_string())? = Some(account.clone());
        save_account(&app, &account).map_err(|e| format!("No se pudo guardar la sesión: {e}"))?;
    }

    Ok(MsAccount { name, uuid })
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<serde_json::Value, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let manifest = updater.check().await.map_err(|e| e.to_string())?;
    match manifest {
        Some(update) => Ok(serde_json::json!({
            "available": true,
            "version": update.version,
            "body": update.body,
            "current_version": update.current_version,
        })),
        None => Ok(serde_json::json!({
            "available": false,
            "version": "",
            "body": "",
            "current_version": env!("CARGO_PKG_VERSION"),
        })),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            use tauri::tray::TrayIconBuilder;
            let _ = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("FuegoCraft Launcher")
                .build(app);
            Ok(())
        })
        .manage(Arc::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            init,
            save_settings,
            server_status,
            open_link,
            open_creator_url,
            open_auth_url,
            pick_folder,
            launch,
            launch_status,
            is_playing,
            is_version_installed,
            account_status,
            ms_login,
            check_update,
            cloud::cloud_status,
            cloud::cloud_creators
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar FuegoCraft Launcher");
}




