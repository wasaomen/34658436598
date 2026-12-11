use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_category")]
    pub category: String,
    pub url: String,
    #[serde(rename = "type", default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub exe: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub run_as_admin: bool,
    #[serde(default)]
    pub latest_json_url: String,
    #[serde(default)]
    pub exe_path: String,
}

fn default_category() -> String { "General".into() }
fn default_kind() -> String { "zip".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledRecord {
    pub version: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub installed_at: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Deserialize)]
struct LauncherSettings {
    #[serde(default)]
    catalog_url: String,
    #[serde(default)]
    install_root: String,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpdate {
    pub id: String,
    pub latest_version: String,
    pub notes: String,
    pub update_available: bool,
}

#[derive(Debug, Deserialize)]
struct LatestRelease {
    version: String,
    #[serde(default)]
    notes: String,
    platforms: HashMap<String, LatestPlatform>,
}

#[derive(Debug, Deserialize)]
struct LatestPlatform {
    url: String,
}

fn default_timeout() -> u64 { 600 }

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn settings_path() -> PathBuf { exe_dir().join("launcher.json") }

fn load_settings() -> LauncherSettings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(LauncherSettings {
            catalog_url: String::new(),
            install_root: String::new(),
            timeout_seconds: default_timeout(),
        })
}

fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| exe_dir());
    base.join("ReLauncher")
}

fn install_root() -> PathBuf {
    let s = load_settings();
    if s.install_root.trim().is_empty() {
        data_dir().join("apps")
    } else {
        PathBuf::from(shellexpand(&s.install_root))
    }
}

fn shellexpand(p: &str) -> String {
    let mut out = p.to_string();
    if let Ok(local) = std::env::var("LOCALAPPDATA") { out = out.replace("%LOCALAPPDATA%", &local); }
    if let Ok(appdata) = std::env::var("APPDATA") { out = out.replace("%APPDATA%", &appdata); }
    if let Ok(user) = std::env::var("USERPROFILE") { out = out.replace("%USERPROFILE%", &user); }
    out
}

fn installed_db() -> PathBuf { data_dir().join("installed.json") }

fn load_installed() -> HashMap<String, InstalledRecord> {
    std::fs::read_to_string(installed_db())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_installed(db: &HashMap<String, InstalledRecord>) -> Result<(), String> {
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(db).map_err(|e| e.to_string())?;
    std::fs::write(installed_db(), json).map_err(|e| e.to_string())
}

fn sanitize(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn safe_file_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "download.bin".to_string()
    } else {
        cleaned
    }
}

fn file_name_from_url(url: &str) -> String {
    let path = url.split(|c| c == '?' || c == '#').next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    safe_file_name(name)
}

// ---------- commands ----------

#[tauri::command]
async fn load_catalog() -> Result<Vec<AppEntry>, String> {
    let s = load_settings();
    let json = if !s.catalog_url.trim().is_empty() {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(s.timeout_seconds))
            .build().map_err(|e| e.to_string())?;
        client.get(&s.catalog_url)
            .send().await.map_err(|e| format!("catalog fetch: {e}"))?
            .text().await.map_err(|e| e.to_string())?
    } else {
        // local apps.json: beside exe (override), else project root (dev),
        // else the catalog embedded at build time (installed builds)
        const EMBEDDED: &str = include_str!("../../apps.json");
        let candidates = [
            exe_dir().join("apps.json"),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../apps.json"),
        ];
        match candidates.iter().find(|p| p.exists()) {
            Some(path) => tokio::fs::read_to_string(path).await.map_err(|e| e.to_string())?,
            None => EMBEDDED.to_string(),
        }
    };

    let json = json.trim_start().to_string();
    let apps: Vec<AppEntry> = if json.starts_with('[') {
        serde_json::from_str(&json).map_err(|e| format!("catalog parse: {e}"))?
    } else {
        #[derive(Deserialize)]
        struct Catalog { #[serde(default)] apps: Vec<AppEntry> }
        serde_json::from_str::<Catalog>(&json).map_err(|e| format!("catalog parse: {e}"))?.apps
    };

    // validate
    let mut seen = std::collections::HashSet::new();
    for a in &apps {
        if a.id.is_empty() || !seen.insert(a.id.to_lowercase()) {
            return Err(format!("bad or duplicate id '{}'", a.id));
        }
        if a.url.is_empty() {
            return Err(format!("'{}': empty url", a.id));
        }
    }

    Ok(apps)
}

#[tauri::command]
fn get_installed() -> HashMap<String, InstalledRecord> {
    load_installed()
}

fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build().map_err(|e| e.to_string())
}

async fn fetch_latest(client: &reqwest::Client, url: &str) -> Result<LatestRelease, String> {
    let text = client.get(url).send().await
        .map_err(|e| format!("latest.json: {e}"))?
        .text().await.map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("latest.json parse: {e}"))
}

fn windows_download_url(rel: &LatestRelease) -> Option<String> {
    if let Some(p) = rel.platforms.get("windows-x86_64") {
        return Some(p.url.clone());
    }
    rel.platforms.iter()
        .find(|(k, _)| k.contains("windows"))
        .map(|(_, p)| p.url.clone())
}

// Entries with latestJsonUrl resolve their real version/download URL
// from a Tauri-updater-style latest.json at install/check time.
async fn resolve_entry(client: &reqwest::Client, entry: &AppEntry) -> Result<AppEntry, String> {
    if entry.latest_json_url.trim().is_empty() {
        return Ok(entry.clone());
    }
    let rel = fetch_latest(client, &entry.latest_json_url).await?;
    let url = windows_download_url(&rel)
        .ok_or_else(|| "latest.json: no windows platform".to_string())?;
    let mut resolved = entry.clone();
    resolved.version = rel.version;
    resolved.url = url;
    Ok(resolved)
}

fn version_newer(a: &str, b: &str) -> bool {
    let pa: Vec<u64> = a.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let pb: Vec<u64> = b.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y { return x > y; }
    }
    false
}

#[tauri::command]
async fn check_updates(apps: Vec<AppEntry>) -> Result<Vec<PendingUpdate>, String> {
    let s = load_settings();
    let client = http_client(s.timeout_seconds)?;
    let installed = load_installed();
    let mut out = Vec::new();
    for app in apps {
        if app.latest_json_url.trim().is_empty() { continue; }
        let rel = match fetch_latest(&client, &app.latest_json_url).await {
            Ok(r) => r,
            Err(_) => continue,
        };
        let update_available = installed.get(&app.id)
            .map(|r| version_newer(&rel.version, &r.version))
            .unwrap_or(false);
        out.push(PendingUpdate {
            id: app.id,
            latest_version: rel.version,
            notes: rel.notes,
            update_available,
        });
    }
    Ok(out)
}

#[tauri::command]
async fn install_app(app: AppHandle, entry: AppEntry) -> Result<(), String> {
    let s = load_settings();
    let client = http_client(s.timeout_seconds)?;
    let _ = app.emit("install-stage", serde_json::json!({ "id": entry.id, "stage": "resolve" }));
    let entry = resolve_entry(&client, &entry).await?;
    let _ = app.emit("install-stage", serde_json::json!({ "id": entry.id, "stage": "resolved", "version": entry.version }));
    let kind = entry.kind.to_lowercase();
    let app_dir = install_root().join(sanitize(&entry.id));
    let cache_dir = data_dir().join("cache");
    tokio::fs::create_dir_all(&cache_dir).await.map_err(|e| e.to_string())?;
    tokio::fs::create_dir_all(&app_dir).await.map_err(|e| e.to_string())?;

    let payload = cache_dir.join(format!(
        "{}-{}-{}", sanitize(&entry.id), safe_file_name(&entry.version), file_name_from_url(&entry.url)));

    // download with progress events
    let _ = app.emit("install-stage", serde_json::json!({ "id": entry.id, "stage": "download" }));
    let resp = client.get(&entry.url).send().await
        .map_err(|e| format!("download: {e}"))?;
    let _ = app.emit("install-stage", serde_json::json!({ "id": entry.id, "stage": "headers", "status": resp.status().as_u16() }));
    if !resp.status().is_success() {
        return Err(format!("download: HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    let mut file = tokio::fs::File::create(&payload).await.map_err(|e| e.to_string())?;
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let mut received: u64 = 0;
    let id = entry.id.clone();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download: {e}"))?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        let _ = app.emit("dl-progress", serde_json::json!({
            "id": id,
            "received": received,
            "total": total.unwrap_or(0),
            "stage": "download"
        }));
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    let _ = app.emit("dl-progress", serde_json::json!({
        "id": entry.id, "frac": 1.0, "stage": "install"
    }));

    // install by kind
    let launched_path = match kind.as_str() {
        "zip" => install_zip(&payload, &app_dir, &entry)?,
        "portable" => install_portable(&payload, &app_dir)?,
        _ => {
            let _ = run_installer(&payload, &entry).await?;
            resolve_installed_exe(&entry)
        }
    };

    let mut db = load_installed();
    db.insert(entry.id.clone(), InstalledRecord {
        version: entry.version.clone(),
        path: launched_path.unwrap_or_default(),
        installed_at: chrono_now(),
        kind: kind.clone(),
    });
    save_installed(&db)?;

    let _ = std::fs::remove_file(&payload);
    Ok(())
}

fn chrono_now() -> String {
    // no chrono dep — seconds since epoch is fine for display purposes
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}", d.as_secs())
}

fn install_zip(zip_path: &Path, app_dir: &Path, entry: &AppEntry) -> Result<Option<String>, String> {
    // clear dir
    if app_dir.exists() {
        for f in std::fs::read_dir(app_dir).map_err(|e| e.to_string())? {
            let p = f.map_err(|e| e.to_string())?.path();
            if p.is_dir() { std::fs::remove_dir_all(&p).map_err(|e| e.to_string())?; }
            else { std::fs::remove_file(&p).map_err(|e| e.to_string())?; }
        }
    }
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("zip: {e}"))?;
    archive.extract(app_dir).map_err(|e| format!("zip extract: {e}"))?;

    resolve_exe(app_dir, &entry.exe)
        .map(Some)
        .ok_or_else(|| if entry.exe.is_empty() {
            "no .exe found in archive; set \"exe\" in catalog".to_string()
        } else {
            format!("'{}' not found inside archive", entry.exe)
        })
}

fn install_portable(src: &Path, app_dir: &Path) -> Result<Option<String>, String> {
    let name = src.file_name().ok_or("bad payload name")?;
    let dest = app_dir.join(name);
    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(Some(dest.to_string_lossy().to_string()))
}

async fn run_installer(path: &Path, entry: &AppEntry) -> Result<Option<String>, String> {
    let p = path.to_path_buf();
    let args = entry.args.clone();
    let admin = entry.run_as_admin;
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = Command::new(&p);
        if !args.is_empty() {
            cmd.args(args.split_whitespace());
        }
        if admin {
            // runas verb is shell-only; use powershell Start-Process -Verb RunAs
            let ps = format!("Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs -Wait",
                p.display().to_string().replace('\'', "''"), args.replace('\'', "''"));
            Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .status()
        } else {
            cmd.status()
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("installer: {e}"))
    .and_then(|st| {
        if st.success() { Ok(None) } else { Err(format!("installer exited: {st}")) }
    })
}

// After an .exe/.msi installer finishes, locate the installed binary so the
// launcher can launch it later. exePath in the catalog wins; otherwise search
// the usual per-user/per-machine install roots for a dir named after the app.
fn resolve_installed_exe(entry: &AppEntry) -> Option<String> {
    if !entry.exe_path.trim().is_empty() {
        let p = PathBuf::from(shellexpand(&entry.exe_path));
        if p.exists() {
            return Some(p.to_string_lossy().to_string());
        }
    }

    let mut roots = Vec::new();
    for var in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "ProgramW6432"] {
        if let Ok(v) = std::env::var(var) {
            roots.push(PathBuf::from(v));
        }
    }
    roots.push(install_root());

    let names = [entry.name.clone(), sanitize(&entry.id)];
    for root in roots {
        for name in &names {
            let dir = root.join(name);
            if !dir.is_dir() { continue; }
            if let Some(exe) = pick_main_exe(&dir) {
                return Some(exe.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn pick_main_exe(dir: &Path) -> Option<PathBuf> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>, depth: u8) {
        if depth > 4 || out.len() > 200 { return; }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out, depth + 1);
            } else if p.extension().map(|x| x == "exe").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    let mut exes = Vec::new();
    walk(dir, &mut exes, 0);
    let dir_stem = dir.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    // prefer exe named like the install dir; skip uninstallers
    exes.sort_by_key(|p| {
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let is_uninstaller = stem.starts_with("uninstall") || stem.starts_with("unins");
        let matches_dir = stem == dir_stem;
        (!matches_dir, is_uninstaller, stem)
    });
    exes.into_iter().find(|p| {
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        !(stem.starts_with("uninstall") || stem.starts_with("unins"))
    })
}

fn resolve_exe(dir: &Path, relative: &str) -> Option<String> {
    if !relative.is_empty() {
        let p = dir.join(relative);
        return p.exists().then(|| p.to_string_lossy().to_string());
    }
    // first .exe anywhere under dir
    fn walk(d: &Path) -> Option<PathBuf> {
        for e in std::fs::read_dir(d).ok()? {
            let p = e.ok()?.path();
            if p.is_dir() {
                if let Some(f) = walk(&p) { return Some(f); }
            } else if p.extension().map(|x| x == "exe").unwrap_or(false) {
                return Some(p);
            }
        }
        None
    }
    walk(dir).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn launch_app(id: String, args: String) -> Result<(), String> {
    let db = load_installed();
    let rec = db.get(&id).ok_or("not installed")?;
    if rec.path.is_empty() || !Path::new(&rec.path).exists() {
        return Err("installed payload missing — reinstall".into());
    }
    let mut cmd = Command::new(&rec.path);
    cmd.current_dir(Path::new(&rec.path).parent().unwrap_or(Path::new(".")));
    if !args.trim().is_empty() {
        cmd.args(args.split_whitespace());
    }
    cmd.spawn().map_err(|e| format!("launch: {e}"))?;
    Ok(())
}

#[tauri::command]
fn open_folder(id: String) -> Result<(), String> {
    let dir = install_root().join(sanitize(&id));
    if !dir.exists() { return Err("not installed yet".into()); }
    Command::new("explorer").arg(&dir).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

fn find_uninstaller(dir: &Path) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut candidates: Vec<PathBuf> = rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().map(|x| x == "exe").unwrap_or(false)
                && p.file_stem().and_then(|s| s.to_str())
                    .map(|s| {
                        let s = s.to_lowercase();
                        s.starts_with("unins") || s == "uninstall"
                    }).unwrap_or(false)
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

#[tauri::command]
async fn uninstall_app(id: String) -> Result<(), String> {
    let db = load_installed();
    let rec = db.get(&id).ok_or("not installed")?.clone();

    if rec.kind == "exe" || rec.kind == "installer" {
        // NSIS-style uninstaller sits next to the launched exe
        let mut uninst = None;
        if !rec.path.is_empty() {
            if let Some(dir) = Path::new(&rec.path).parent() {
                uninst = find_uninstaller(dir);
            }
        }
        if uninst.is_none() {
            uninst = find_uninstaller(&install_root().join(sanitize(&id)));
        }
        let uninst = uninst.ok_or("uninstaller not found")?;
        let p = uninst.clone();
        tauri::async_runtime::spawn_blocking(move || {
            Command::new(&p).arg("/S").status()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("uninstaller: {e}"))?;
    } else {
        let dir = install_root().join(sanitize(&id));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
    }

    // drop bookkeeping dir for exe-kind too (payload staging only)
    let stage = install_root().join(sanitize(&id));
    if stage.exists() {
        let _ = std::fs::remove_dir_all(&stage);
    }

    let mut db = load_installed();
    db.remove(&id);
    save_installed(&db)?;
    Ok(())
}

fn check_self_update(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        use tauri_plugin_updater::UpdaterExt;
        let updater = match app.updater() {
            Ok(u) => u,
            Err(_) => return,
        };
        let update = match updater.check().await {
            Ok(Some(u)) => u,
            _ => return,
        };
        let version = update.version.clone();
        let _ = app.emit("self-update", serde_json::json!({
            "stage": "install", "version": version
        }));
        if update.download_and_install(|_, _| {}, || {}).await.is_ok() {
            app.restart();
        } else {
            let _ = app.emit("self-update", serde_json::json!({ "stage": "error" }));
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            load_catalog, get_installed, check_updates, install_app, launch_app, open_folder, uninstall_app
        ])
        .setup(|app| {
            check_self_update(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
