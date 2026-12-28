//! Embedded desktop `holo-server` launcher (`holo-desktop --server-only`) and
//! zero-admin user-level background autostart (Linux `systemd --user`/XDG,
//! macOS `LaunchAgent`, Windows `HKCU\...\Run`).

use std::path::{Path, PathBuf};

use manga_core::ui::{AppCmd, DesktopServerCmd, DesktopServerStatus};

use crate::host::{Msg, Sender};

#[cfg(feature = "appstore")]
mod imp {
    use super::*;

    pub fn maybe_run_server_only() -> Option<i32> {
        None
    }

    pub struct Manager;

    impl Manager {
        pub fn new(_app_data: PathBuf, _send: Sender) -> Self {
            Self
        }
        pub fn startup(&self, _enabled: bool) {}
        pub fn handle(&self, _cmd: &AppCmd) -> bool {
            false
        }
        pub fn stop_if_ephemeral(&self) {}
    }
}

#[cfg(not(feature = "appstore"))]
mod imp {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use holo_server::config::{ServerConfig, admin_key_path};
    use holo_sync_client::{local_lan_ipv4s, passphrase_path, read_secret, save_secret};
    use serde_json::Value;

    struct ServerFileLogger {
        level: log::LevelFilter,
        file: Option<Mutex<fs::File>>,
    }

    impl log::Log for ServerFileLogger {
        fn enabled(&self, meta: &log::Metadata) -> bool {
            meta.level() <= self.level
        }
        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let line = format!("[{}] {}\n", record.level(), record.args());
            if let Some(ref m) = self.file
                && let Ok(mut f) = m.lock()
            {
                let _ = f.write_all(line.as_bytes());
                let _ = f.flush();
            }
        }
        fn flush(&self) {}
    }

    /// Runs headless `holo-server` when `--server-only` is passed, returning the exit code.
    pub fn maybe_run_server_only() -> Option<i32> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if !args.iter().any(|a| a == "--server-only") {
            return None;
        }
        let mut data_dir: Option<PathBuf> = None;
        let mut bind: Option<String> = None;
        let mut sync_bind: Option<String> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--data" => {
                    i += 1;
                    if let Some(v) = args.get(i) {
                        data_dir = Some(PathBuf::from(v));
                    }
                }
                "--bind" => {
                    i += 1;
                    if let Some(v) = args.get(i) {
                        bind = Some(v.clone());
                    }
                }
                "--sync-bind" => {
                    i += 1;
                    if let Some(v) = args.get(i) {
                        sync_bind = Some(v.clone());
                    }
                }
                _ => {}
            }
            i += 1;
        }

        let dir = data_dir.unwrap_or_else(|| server_dir(&crate::data_dir()));
        let _ = fs::create_dir_all(&dir);
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("server.log"))
            .ok()
            .map(Mutex::new);
        let logger = Box::leak(Box::new(ServerFileLogger {
            level: log::LevelFilter::Info,
            file,
        }));
        let _ = log::set_logger(logger).map(|_| log::set_max_level(log::LevelFilter::Info));

        match holo_server::run_headless(dir, bind, sync_bind) {
            Ok(()) => Some(0),
            Err(e) => {
                log::error!("holo-server failed: {e}");
                Some(1)
            }
        }
    }

    pub fn server_dir(app_data: &Path) -> PathBuf {
        app_data.join("holo-server")
    }

    fn port_of_bind(bind: &str) -> u16 {
        bind.rsplit(':')
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(48222)
    }

    fn short_agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(800)))
            .timeout_connect(Some(Duration::from_millis(400)))
            .http_status_as_error(false)
            .build()
            .into()
    }

    fn fetch_status_json(dir: &Path, port: u16) -> Option<Value> {
        let url = format!("http://127.0.0.1:{port}/api/status");
        let agent = short_agent();
        let mut req = agent.get(&url);
        if let Some(key) = read_secret(&admin_key_path(dir)) {
            req = req.header("X-Holo-Admin", &key);
        }
        let mut resp = req.call().ok()?;
        if resp.status().as_u16() != 200 {
            return None;
        }
        let body = resp.body_mut().read_to_string().ok()?;
        serde_json::from_str::<Value>(&body).ok()
    }

    fn post_shutdown(dir: &Path, port: u16) -> bool {
        let url = format!("http://127.0.0.1:{port}/api/action/shutdown");
        let agent = short_agent();
        let mut req = agent.post(&url);
        if let Some(key) = read_secret(&admin_key_path(dir)) {
            req = req.header("X-Holo-Admin", &key);
        }
        req.send_empty()
            .map(|r| r.status().as_u16() == 200)
            .unwrap_or(false)
    }

    fn post_config(dir: &Path, port: u16, cfg: &ServerConfig, sync_pass: Option<&str>) -> Result<(), String> {
        let url = format!("http://127.0.0.1:{port}/api/config");
        let mut patch = serde_json::json!({ "config": cfg });
        if let Some(p) = sync_pass {
            patch["sync_passphrase"] = Value::String(p.to_string());
        }
        let payload = serde_json::to_vec(&patch).map_err(|e| e.to_string())?;
        let agent = short_agent();
        let mut req = agent.post(&url).header("Content-Type", "application/json");
        if let Some(key) = read_secret(&admin_key_path(dir)) {
            req = req.header("X-Holo-Admin", &key);
        }
        let resp = req.send(&payload).map_err(|e| e.to_string())?;
        if resp.status().as_u16() == 200 {
            Ok(())
        } else {
            Err(format!("server returned HTTP {}", resp.status().as_u16()))
        }
    }

    fn probe_status(app_data: &Path) -> DesktopServerStatus {
        let dir = server_dir(app_data);
        let cfg = ServerConfig::load(&dir);
        let port = port_of_bind(&cfg.http_bind);
        let dashboard_url = format!("http://127.0.0.1:{port}");
        let lan_ip = local_lan_ipv4s().into_iter().next().unwrap_or_default();
        let default_lan_url = if lan_ip.is_empty() {
            String::new()
        } else {
            format!("http://{lan_ip}:{port}")
        };
        let autostart = is_autostart_enabled();

        if let Some(v) = fetch_status_json(&dir, port) {
            let c = v.get("config");
            let setup_uri = v
                .get("setup_uri")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let cache_backend = c
                .and_then(|o| o.get("cache_backend"))
                .and_then(Value::as_str)
                .unwrap_or(&cfg.cache_backend)
                .to_string();
            let cache_cap_mb = c
                .and_then(|o| o.get("e2ee_cache_cap_mb"))
                .and_then(Value::as_u64)
                .unwrap_or(cfg.e2ee_cache_cap_mb);
            let hls_cache_enabled = c
                .and_then(|o| o.get("hls_cache_enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(cfg.hls_cache_enabled);
            DesktopServerStatus {
                running: true,
                starting: false,
                autostart,
                dashboard_url,
                lan_url: default_lan_url,
                setup_uri,
                cache_backend,
                cache_cap_mb,
                hls_cache_enabled,
                error: String::new(),
            }
        } else {
            DesktopServerStatus {
                running: false,
                starting: false,
                autostart,
                dashboard_url,
                lan_url: default_lan_url,
                setup_uri: String::new(),
                cache_backend: cfg.cache_backend,
                cache_cap_mb: cfg.e2ee_cache_cap_mb,
                hls_cache_enabled: cfg.hls_cache_enabled,
                error: String::new(),
            }
        }
    }

    fn ensure_initial_server_config(dir: &Path) -> Result<ServerConfig, String> {
        fs::create_dir_all(dir).map_err(|e| format!("create server dir: {e}"))?;
        let cfg_path = dir.join("config.json");
        let mut cfg = ServerConfig::load(dir);
        if !cfg_path.exists() {
            cfg.cache_backend = "disk".to_string();
            cfg.e2ee_cache_cap_mb = 5120;
            cfg.save(dir).map_err(|e| format!("save server config: {e}"))?;
        }
        Ok(cfg)
    }

    fn spawn_daemon(exe: &Path, dir: &Path) -> Result<(), String> {
        let mut cmd = Command::new(exe);
        cmd.arg("--server-only")
            .arg("--data")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        }
        cmd.spawn().map(|_| ()).map_err(|e| format!("spawn server: {e}"))
    }

    fn kill_by_pid_file(dir: &Path) {
        let Ok(raw) = fs::read_to_string(holo_server::pid_file_path(dir)) else {
            return;
        };
        let Ok(pid) = raw.trim().parse::<u32>() else {
            return;
        };
        if pid == 0 {
            return;
        }
        #[cfg(unix)]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn stop_sync(app_data: &Path) -> DesktopServerStatus {
        let dir = server_dir(app_data);
        let cfg = ServerConfig::load(&dir);
        let port = port_of_bind(&cfg.http_bind);
        if fetch_status_json(&dir, port).is_some() {
            let _ = post_shutdown(&dir, port);
            let deadline = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < deadline {
                if fetch_status_json(&dir, port).is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if fetch_status_json(&dir, port).is_some() {
                kill_by_pid_file(&dir);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        probe_status(app_data)
    }

    fn run_cmd(app_data: &Path, cmd: DesktopServerCmd) -> DesktopServerStatus {
        let dir = server_dir(app_data);
        match cmd {
            DesktopServerCmd::Probe => probe_status(app_data),
            DesktopServerCmd::Start { sync_passphrase } => {
                let st = probe_status(app_data);
                if st.running {
                    return st;
                }
                if let Err(e) = ensure_initial_server_config(&dir) {
                    let mut out = probe_status(app_data);
                    out.error = e;
                    return out;
                }
                let desktop_pass = sync_passphrase.or_else(|| read_secret(&passphrase_path(app_data)));
                if let Some(ref p) = desktop_pass
                    && !p.trim().is_empty()
                    && !passphrase_path(&dir).exists()
                {
                    let _ = save_secret(&passphrase_path(&dir), p.trim());
                }
                let exe = match std::env::current_exe() {
                    Ok(p) => p,
                    Err(e) => {
                        let mut out = probe_status(app_data);
                        out.error = format!("locate executable: {e}");
                        return out;
                    }
                };
                if let Err(e) = spawn_daemon(&exe, &dir) {
                    let mut out = probe_status(app_data);
                    out.error = e;
                    return out;
                }
                let deadline = Instant::now() + Duration::from_millis(3500);
                while Instant::now() < deadline {
                    let s = probe_status(app_data);
                    if s.running {
                        return s;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                let mut out = probe_status(app_data);
                out.error = "Holo Server did not start within 3.5 s (check server.log)".into();
                out
            }
            DesktopServerCmd::Stop => stop_sync(app_data),
            DesktopServerCmd::SetAutostart(enabled) => {
                let res = std::env::current_exe()
                    .map_err(|e| format!("locate executable: {e}"))
                    .and_then(|exe| set_autostart(enabled, &exe, &dir));
                let mut st = probe_status(app_data);
                if let Err(e) = res {
                    st.error = e;
                }
                st
            }
            DesktopServerCmd::Configure {
                cache_backend,
                cache_cap_mb,
                hls_cache_enabled,
                sync_passphrase,
            } => {
                let mut cfg = match ensure_initial_server_config(&dir) {
                    Ok(c) => c,
                    Err(e) => {
                        let mut out = probe_status(app_data);
                        out.error = e;
                        return out;
                    }
                };
                cfg.cache_backend = cache_backend;
                if cache_cap_mb > 0 {
                    cfg.e2ee_cache_cap_mb = cache_cap_mb;
                }
                cfg.hls_cache_enabled = hls_cache_enabled;
                let pass = sync_passphrase.or_else(|| read_secret(&passphrase_path(app_data)));
                let port = port_of_bind(&cfg.http_bind);
                let res = if fetch_status_json(&dir, port).is_some() {
                    post_config(&dir, port, &cfg, pass.as_deref())
                } else {
                    if let Some(ref p) = pass
                        && !p.trim().is_empty()
                    {
                        let _ = save_secret(&passphrase_path(&dir), p.trim());
                    }
                    cfg.save(&dir).map_err(|e| format!("save server config: {e}"))
                };
                let mut st = probe_status(app_data);
                if let Err(e) = res {
                    st.error = e;
                }
                st
            }
        }
    }

    pub struct Manager {
        app_data: PathBuf,
        send: Sender,
    }

    impl Manager {
        pub fn new(app_data: PathBuf, send: Sender) -> Self {
            Self { app_data, send }
        }

        fn dispatch(&self, cmd: DesktopServerCmd) {
            let data = self.app_data.clone();
            let send = self.send.clone();
            let _ = std::thread::Builder::new()
                .name("holo-desktop-srv-ctl".into())
                .spawn(move || {
                    let st = run_cmd(&data, cmd);
                    send(Msg::DesktopServer(st));
                });
        }

        pub fn startup(&self, enabled: bool) {
            if enabled {
                self.dispatch(DesktopServerCmd::Start { sync_passphrase: None });
            } else {
                self.dispatch(DesktopServerCmd::Probe);
            }
        }

        pub fn handle(&self, cmd: &AppCmd) -> bool {
            let AppCmd::DesktopServer(scmd) = cmd else {
                return false;
            };
            self.dispatch(scmd.clone());
            true
        }

        pub fn stop_if_ephemeral(&self) {
            if !is_autostart_enabled() {
                let _ = stop_sync(&self.app_data);
            }
        }
    }

    // --- Zero-admin user-level autostart helpers ---

    pub(crate) fn escape_xml(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    pub(crate) fn quote_exec_arg(s: &str) -> String {
        if s.contains([' ', '\t', '"', '\\']) {
            format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            s.to_string()
        }
    }

    pub(crate) fn render_systemd_unit(exe: &Path, server_dir: &Path) -> String {
        let exe_s = quote_exec_arg(&exe.to_string_lossy());
        let dir_s = quote_exec_arg(&server_dir.to_string_lossy());
        format!(
            "[Unit]\nDescription=Holo Manga local server\nAfter=network-online.target\n\n\
[Service]\nType=simple\nExecStart={exe_s} --server-only --data {dir_s}\nRestart=on-failure\nRestartSec=5\n\n\
[Install]\nWantedBy=default.target\n"
        )
    }

    pub(crate) fn render_xdg_desktop(exe: &Path, server_dir: &Path) -> String {
        let exe_s = quote_exec_arg(&exe.to_string_lossy());
        let dir_s = quote_exec_arg(&server_dir.to_string_lossy());
        format!(
            "[Desktop Entry]\nType=Application\nName=Holo Manga Server\n\
Exec={exe_s} --server-only --data {dir_s}\nHidden=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
        )
    }

    pub(crate) fn render_launchd_plist(exe: &Path, server_dir: &Path) -> String {
        let exe_x = escape_xml(&exe.to_string_lossy());
        let dir_x = escape_xml(&server_dir.to_string_lossy());
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>dev.holomanga.server</string>\n\
  <key>ProgramArguments</key>\n  <array>\n    <string>{exe_x}</string>\n    <string>--server-only</string>\n\
    <string>--data</string>\n    <string>{dir_x}</string>\n  </array>\n\
  <key>RunAtLoad</key><true/>\n  <key>ProcessType</key><string>Background</string>\n</dict>\n</plist>\n"
        )
    }

    pub(crate) fn format_windows_run_value(exe: &Path, server_dir: &Path) -> String {
        format!("\"{}\" --server-only --data \"{}\"", exe.to_string_lossy(), server_dir.to_string_lossy())
    }

    #[cfg(target_os = "linux")]
    fn xdg_config_dir() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }

    #[cfg(target_os = "linux")]
    fn is_autostart_enabled() -> bool {
        let Some(cfg) = xdg_config_dir() else {
            return false;
        };
        let unit = cfg.join("systemd/user/holo-manga-server.service");
        let desktop = cfg.join("autostart/holo-manga-server.desktop");
        if desktop.exists() {
            return true;
        }
        if !unit.exists() {
            return false;
        }
        Command::new("systemctl")
            .args(["--user", "is-enabled", "holo-manga-server.service"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(true)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_autostart(enabled: bool, exe: &Path, server_dir: &Path) -> Result<(), String> {
        let cfg = xdg_config_dir().ok_or("HOME / XDG_CONFIG_HOME not set")?;
        let unit_dir = cfg.join("systemd/user");
        let unit_path = unit_dir.join("holo-manga-server.service");
        let desk_dir = cfg.join("autostart");
        let desk_path = desk_dir.join("holo-manga-server.desktop");

        if enabled {
            fs::create_dir_all(&unit_dir).map_err(|e| e.to_string())?;
            fs::write(&unit_path, render_systemd_unit(exe, server_dir)).map_err(|e| e.to_string())?;
            let ok_reload = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            let ok_enable = ok_reload
                && Command::new("systemctl")
                    .args(["--user", "enable", "holo-manga-server.service"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
            if !ok_enable {
                // Fallback to XDG autostart when systemd --user is unavailable.
                let _ = fs::remove_file(&unit_path);
                fs::create_dir_all(&desk_dir).map_err(|e| e.to_string())?;
                fs::write(&desk_path, render_xdg_desktop(exe, server_dir)).map_err(|e| e.to_string())?;
            }
            Ok(())
        } else {
            let _ = Command::new("systemctl")
                .args(["--user", "disable", "holo-manga-server.service"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_file(&unit_path);
            let _ = fs::remove_file(&desk_path);
            let _ = Command::new("systemctl")
                .args(["--user", "daemon-reload"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            Ok(())
        }
    }

    #[cfg(target_os = "macos")]
    fn launch_agent_path() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/LaunchAgents/dev.holomanga.server.plist"))
    }

    #[cfg(target_os = "macos")]
    fn is_autostart_enabled() -> bool {
        launch_agent_path().is_some_and(|p| p.exists())
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_autostart(enabled: bool, exe: &Path, server_dir: &Path) -> Result<(), String> {
        let path = launch_agent_path().ok_or("HOME not set")?;
        if enabled {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&path, render_launchd_plist(exe, server_dir)).map_err(|e| e.to_string())?;
            Ok(())
        } else {
            let uid = unsafe { libc::getuid() };
            let _ = Command::new("launchctl")
                .args(["bootout", &format!("gui/{uid}/dev.holomanga.server")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            Ok(())
        }
    }

    #[cfg(windows)]
    fn is_autostart_enabled() -> bool {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("reg.exe")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "HoloMangaServer",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    #[cfg(windows)]
    pub(crate) fn set_autostart(enabled: bool, exe: &Path, server_dir: &Path) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let status = if enabled {
            let val = format_windows_run_value(exe, server_dir);
            Command::new("reg.exe")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "HoloMangaServer",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &val,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| e.to_string())?
        } else {
            Command::new("reg.exe")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "HoloMangaServer",
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| e.to_string())?
        };
        if enabled && !status.success() {
            return Err(format!("reg.exe exited with {status}"));
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn autostart_templates_format_and_escape_cleanly() {
            let exe = Path::new("/opt/Holo Manga/holo-desktop");
            let dir = Path::new("/home/u/Library/Application Support/holo & server");

            let unit = render_systemd_unit(exe, dir);
            assert!(unit.contains("ExecStart=\"/opt/Holo Manga/holo-desktop\" --server-only --data \"/home/u/Library/Application Support/holo & server\""));
            assert!(unit.contains("WantedBy=default.target"));

            let xdg = render_xdg_desktop(exe, dir);
            assert!(xdg.contains("Type=Application"));
            assert!(xdg.contains("NoDisplay=true"));

            let plist = render_launchd_plist(exe, dir);
            assert!(plist.contains("<string>dev.holomanga.server</string>"));
            assert!(plist.contains("holo &amp; server"));
            assert!(plist.contains("<key>RunAtLoad</key><true/>"));

            let win = format_windows_run_value(
                Path::new(r"C:\Program Files\Holo Manga\holo-desktop.exe"),
                Path::new(r"C:\Users\me\AppData\Local\holo-server"),
            );
            assert_eq!(
                win,
                r#""C:\Program Files\Holo Manga\holo-desktop.exe" --server-only --data "C:\Users\me\AppData\Local\holo-server""#
            );
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn linux_set_autostart_respects_xdg_config_home() {
            let tmp = std::env::temp_dir().join(format!("holo-autostart-test-{}", std::process::id()));
            let _ = fs::remove_dir_all(&tmp);
            fs::create_dir_all(&tmp).unwrap();
            let prev = std::env::var_os("XDG_CONFIG_HOME");
            unsafe { std::env::set_var("XDG_CONFIG_HOME", &tmp); }
            let exe = Path::new("/usr/bin/holo-desktop");
            let sdir = tmp.join("srv");
            let res = set_autostart(true, exe, &sdir);
            assert!(res.is_ok(), "{res:?}");
            let unit = tmp.join("systemd/user/holo-manga-server.service");
            let desk = tmp.join("autostart/holo-manga-server.desktop");
            assert!(unit.exists() || desk.exists(), "expected autostart file to be created");
            let _ = set_autostart(false, exe, &sdir);
            assert!(!unit.exists() && !desk.exists(), "expected autostart files removed");
            match prev {
                Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v); },
                None => unsafe { std::env::remove_var("XDG_CONFIG_HOME"); },
            }
            let _ = fs::remove_dir_all(&tmp);
        }
    }
}

pub use imp::{Manager, maybe_run_server_only};
