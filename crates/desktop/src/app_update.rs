//! Desktop self-update: checks GitHub Releases, downloads and SHA-256-verifies
//! installers or binaries, stages in-place replacement where possible, and relaunches.

use crate::addons::{CANCELLED, Stop, Throttle};
use manga_core::app_update::{
    CURRENT_VERSION, MAX_CHECKSUM_BYTES, ReleaseInfo, UpdateTarget, api_url, is_allowed_url_with, parse_sha256_for,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const USER_AGENT: &str = concat!("Holo Manga/", env!("CARGO_PKG_VERSION"));
const RELAUNCH_WAIT_PREFIX: &str = "--relaunch-wait-pid=";
const DOWNLOAD_MAX_ATTEMPTS: usize = 3;

/// Result of applying a downloaded desktop update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedUpdate {
    /// True when the updated binary/bundle is in place and the app should relaunch into it.
    pub restart_needed: bool,
    /// True when an external silent installer (e.g. NSIS `/S /RELAUNCH`) has been launched and
    /// needs this process to exit immediately so file locks release.
    pub exit_immediately: bool,
    /// Pre-swap path to relaunch (important on Linux/macOS where `/proc/self/exe` tracks the moved `.old` inode).
    pub relaunch_path: Option<PathBuf>,
    pub note: String,
}

/// Optional loopback-only update feed URL (`HOLO_UPDATE_URL=http://127.0.0.1:...`) for automated E2E tests.
/// Non-loopback URLs are ignored so the production HTTPS GitHub allow-list can never be bypassed.
fn loopback_override_url() -> Option<String> {
    let raw = std::env::var("HOLO_UPDATE_URL").ok()?;
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") && is_allowed_url_with(trimmed, true) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// When relaunched by an updating process (`--relaunch-wait-pid=<pid>`), waits briefly for the
/// previous process to exit cleanly so `.old` binaries unlock and SQLite/GPU handles are free.
pub fn wait_for_relaunch_parent() {
    let Some(pid) = std::env::args().find_map(|a| a.strip_prefix(RELAUNCH_WAIT_PREFIX).and_then(|s| s.parse::<u32>().ok())) else {
        return;
    };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    wait_for_pid_exit(pid, Duration::from_secs(8));
}

#[cfg(unix)]
fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    let deadline = std::time::Instant::now() + timeout;
    let raw = pid as libc::pid_t;
    while std::time::Instant::now() < deadline {
        // SAFETY: `kill(pid, 0)` only probes process existence without sending a signal.
        let rc = unsafe { libc::kill(raw, 0) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ESRCH) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handles: i32, process_id: u32) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, millis: u32) -> u32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: Standard Win32 synchronization handle for an existing PID; closed immediately after wait.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            let _ = WaitForSingleObject(handle, ms);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn wait_for_pid_exit(_pid: u32, _timeout: Duration) {}

pub fn detect_linux_target(exe: &Path, in_flatpak: bool, has_dpkg: bool, has_rpm: bool, has_pacman: bool) -> UpdateTarget {
    if in_flatpak || exe.starts_with("/app") {
        return UpdateTarget::LinuxFlatpak;
    }
    let packaged = exe.starts_with("/usr/bin") || exe.starts_with("/usr/local/bin") || exe.starts_with("/opt");
    if packaged {
        if has_dpkg {
            return UpdateTarget::LinuxDeb;
        }
        if has_rpm {
            return UpdateTarget::LinuxRpm;
        }
        if has_pacman {
            return UpdateTarget::LinuxArch;
        }
    }
    UpdateTarget::LinuxBin
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn detect_windows_target(exe: &Path) -> UpdateTarget {
    let installed = exe.parent().is_some_and(|dir| dir.join("Uninstall.exe").is_file() || dir.join("uninstall.exe").is_file());
    if installed {
        UpdateTarget::WindowsSetup
    } else {
        UpdateTarget::WindowsX64
    }
}

pub fn detect_target() -> UpdateTarget {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().unwrap_or_default();
        detect_windows_target(&exe)
    }
    #[cfg(target_os = "macos")]
    {
        UpdateTarget::MacosArm64
    }
    #[cfg(target_os = "linux")]
    {
        let exe = std::env::current_exe().unwrap_or_default();
        let in_path = |bin: &str| {
            std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).any(|dir| dir.join(bin).is_file()))
                .unwrap_or(false)
        };
        detect_linux_target(&exe, std::env::var_os("FLATPAK_ID").is_some(), in_path("dpkg"), in_path("rpm"), in_path("pacman"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        UpdateTarget::LinuxBin
    }
}

/// Removes leftover `.old` / `.new` binaries and stale `.part` / old staged downloads from earlier updates.
pub fn cleanup_old_binary(data_dir: &Path) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(suffixed_path(&exe, ".old"));
        let _ = std::fs::remove_file(suffixed_path(&exe, ".new"));
        #[cfg(target_os = "macos")]
        if let Some(bundle) = enclosing_app_bundle(&exe) {
            let _ = std::fs::remove_dir_all(suffixed_path(&bundle, ".old"));
            let _ = std::fs::remove_dir_all(suffixed_path(&bundle, ".new"));
        }
    }
    let stage = data_dir.join("app-update");
    if let Ok(entries) = std::fs::read_dir(&stage) {
        let now = std::time::SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            let is_part = path.extension().and_then(|s| s.to_str()) == Some("part");
            let is_old = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > Duration::from_secs(3600));
            if is_part || is_old {
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

fn suffixed_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

#[cfg(any(target_os = "macos", test))]
fn enclosing_app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().and_then(|s| s.to_str()) == Some("app"))
        .map(Path::to_path_buf)
}

fn build_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn check_release(include_prerelease: bool) -> Result<Option<ReleaseInfo>, String> {
    if let Some(url) = loopback_override_url() {
        return check_release_at(&url, include_prerelease, detect_target(), true);
    }
    check_release_at(&api_url(include_prerelease), include_prerelease, detect_target(), false)
}

pub fn check_release_at(url: &str, include_prerelease: bool, target: UpdateTarget, allow_loopback: bool) -> Result<Option<ReleaseInfo>, String> {
    holo_js_host::check_github_release(&build_agent(), url, USER_AGENT, include_prerelease, target, CURRENT_VERSION, allow_loopback)
}

fn safe_filename(name: &str) -> Result<&str, String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Update filename is not valid".into());
    }
    Ok(name)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn download_and_verify(
    dir: &Path,
    url: &str,
    filename: &str,
    expected_size: u64,
    expected_sha256: &str,
    checksums_url: &str,
    stop: &Stop,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let allow_loopback = loopback_override_url().is_some();
    download_and_verify_with(dir, url, filename, expected_size, expected_sha256, checksums_url, stop, allow_loopback, on_progress)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("Couldn't read downloaded update: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("Couldn't hash downloaded update: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn fetch_checksum_with_retry(agent: &ureq::Agent, checksums_url: &str, filename: &str) -> Option<String> {
    if checksums_url.is_empty() {
        return None;
    }
    for attempt in 0..2 {
        if let Ok(cs_resp) = agent.get(checksums_url).header("User-Agent", USER_AGENT).call()
            && (200..300).contains(&cs_resp.status().as_u16())
        {
            let mut cs_text = String::new();
            if cs_resp.into_body().into_reader().take(MAX_CHECKSUM_BYTES).read_to_string(&mut cs_text).is_ok()
                && let Some(hash) = parse_sha256_for(&cs_text, filename)
            {
                return Some(hash);
            }
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn download_and_verify_with(
    dir: &Path,
    url: &str,
    filename: &str,
    expected_size: u64,
    expected_sha256: &str,
    checksums_url: &str,
    stop: &Stop,
    allow_loopback: bool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let filename = safe_filename(filename)?;
    if !is_allowed_url_with(url, allow_loopback) {
        return Err("Download address is not on the update allow-list".into());
    }
    if !checksums_url.is_empty() && !is_allowed_url_with(checksums_url, allow_loopback) {
        return Err("Checksum address is not on the update allow-list".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't prepare update folder: {e}"))?;
    let dest = dir.join(filename);
    let part = dir.join(format!("{filename}.part"));
    let _ = std::fs::remove_file(&part);

    let agent = build_agent();
    let mut done = 0u64;
    let mut total = expected_size;
    let mut throttle = Throttle::new();
    let mut buf = [0u8; 64 * 1024];
    on_progress(0, total);

    for attempt in 0..DOWNLOAD_MAX_ATTEMPTS {
        if stop.pressed() {
            let _ = std::fs::remove_file(&part);
            return Err(CANCELLED.into());
        }
        let mut req = agent.get(url).header("User-Agent", USER_AGENT);
        if done > 0 {
            req = req.header("Range", &format!("bytes={done}-"));
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(e) => {
                if attempt + 1 < DOWNLOAD_MAX_ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
                    continue;
                }
                let _ = std::fs::remove_file(&part);
                return Err(format!("Couldn't download update: {e}"));
            }
        };
        let status = resp.status().as_u16();
        let resumed = done > 0 && status == 206;
        if !resumed && !(200..300).contains(&status) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("Download returned HTTP {status}"));
        }
        let header_len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if !resumed {
            done = 0;
            if expected_size == 0 && header_len > 0 {
                total = header_len;
            }
        } else if expected_size == 0 && header_len > 0 {
            total = done.saturating_add(header_len);
        }

        let mut file = if resumed {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part)
                .map_err(|e| format!("Couldn't resume update file: {e}"))?
        } else {
            std::fs::File::create(&part).map_err(|e| format!("Couldn't save update file: {e}"))?
        };
        let mut reader = resp.into_body().into_reader();
        let mut io_failed = None;
        loop {
            if stop.pressed() {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(CANCELLED.into());
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = file.write_all(&buf[..n]) {
                        drop(file);
                        let _ = std::fs::remove_file(&part);
                        return Err(format!("Couldn't write update file: {e}"));
                    }
                    done = done.saturating_add(n as u64);
                    if throttle.due(done, total) {
                        on_progress(done, total);
                    }
                }
                Err(e) => {
                    io_failed = Some(format!("Download interrupted: {e}"));
                    break;
                }
            }
        }
        if let Err(e) = file.flush() {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err(format!("Couldn't finish update file: {e}"));
        }
        drop(file);

        if let Some(err) = io_failed {
            if attempt + 1 < DOWNLOAD_MAX_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
                continue;
            }
            let _ = std::fs::remove_file(&part);
            return Err(err);
        }

        if expected_size > 0 && done != expected_size {
            if attempt + 1 < DOWNLOAD_MAX_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
                continue;
            }
            let _ = std::fs::remove_file(&part);
            return Err(format!("Downloaded update was incomplete ({done} of {expected_size} bytes)"));
        }
        break;
    }

    on_progress(done, total.max(done));

    let actual_hash = sha256_file(&part).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    let mut wanted_hash = (!expected_sha256.is_empty()).then(|| expected_sha256.to_string());
    if wanted_hash.is_none() {
        wanted_hash = fetch_checksum_with_retry(&agent, checksums_url, filename);
    }
    if let Some(expected_hash) = wanted_hash
        && !actual_hash.eq_ignore_ascii_case(&expected_hash)
    {
        let _ = std::fs::remove_file(&part);
        return Err("Downloaded update failed SHA-256 verification".into());
    }

    if let Err(e) = std::fs::rename(&part, &dest) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Couldn't finalize downloaded file: {e}"));
    }
    Ok(dest)
}

/// Replaces `exe` with `downloaded` on Unix by staging `<exe>.new`, marking executable, and
/// rotating `exe -> <exe>.old -> <exe>.new -> exe`.
pub fn swap_unix_binary(downloaded: &Path, exe: &Path) -> Result<(), String> {
    let staged = suffixed_path(exe, ".new");
    let backup = suffixed_path(exe, ".old");
    std::fs::copy(downloaded, &staged).map_err(|e| format!("Couldn't stage new binary: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)) {
            let _ = std::fs::remove_file(&staged);
            return Err(format!("Couldn't mark new binary executable: {e}"));
        }
    }
    let _ = std::fs::remove_file(&backup);
    if exe.exists()
        && let Err(e) = std::fs::rename(exe, &backup)
    {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Couldn't move current binary aside: {e}"));
    }
    if let Err(e) = std::fs::rename(&staged, exe) {
        if backup.exists() {
            let _ = std::fs::rename(&backup, exe);
        }
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Couldn't install new binary: {e}"));
    }
    Ok(())
}

#[cfg(windows)]
fn swap_windows_binary(downloaded: &Path, exe: &Path) -> Result<(), String> {
    let staged = suffixed_path(exe, ".new");
    let backup = suffixed_path(exe, ".old");
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(&backup);
    // Copy to `<exe>.new` in the target directory first so disk-space or permission failures
    // happen cleanly before touching the running executable.
    std::fs::copy(downloaded, &staged).map_err(|e| format!("Couldn't stage updated executable: {e}"))?;
    if let Err(e) = std::fs::rename(exe, &backup) {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Couldn't rename current executable: {e}"));
    }
    if let Err(e) = std::fs::rename(&staged, exe) {
        let _ = std::fs::rename(&backup, exe);
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Couldn't install updated executable: {e}"));
    }
    Ok(())
}

fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't open Explorer: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't open update file: {e}"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't open update file: {e}"))
    }
}

#[cfg(target_os = "macos")]
fn install_macos_dmg(dmg: &Path, bundle: &Path) -> Result<(), String> {
    let mount_dir = dmg.with_file_name("dmg-mount");
    let _ = std::fs::remove_dir_all(&mount_dir);
    std::fs::create_dir_all(&mount_dir).map_err(|e| format!("Couldn't create mount point: {e}"))?;
    let attach = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount_dir)
        .arg(dmg)
        .output()
        .map_err(|e| format!("Couldn't run hdiutil: {e}"))?;
    if !attach.status.success() {
        let _ = std::fs::remove_dir(&mount_dir);
        return Err(format!("Couldn't mount disk image: {}", String::from_utf8_lossy(&attach.stderr).trim()));
    }

    let result = (|| -> Result<(), String> {
        let mut source_app = mount_dir.join("Holo Manga.app");
        if !source_app.is_dir()
            && let Ok(entries) = std::fs::read_dir(&mount_dir)
        {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && p.extension().and_then(|s| s.to_str()) == Some("app") {
                    source_app = p;
                    break;
                }
            }
        }
        if !source_app.is_dir() {
            return Err("Disk image did not contain Holo Manga.app".into());
        }
        let staged = suffixed_path(bundle, ".new");
        let backup = suffixed_path(bundle, ".old");
        let _ = std::fs::remove_dir_all(&staged);
        let _ = std::fs::remove_dir_all(&backup);

        let ditto = Command::new("ditto")
            .arg(&source_app)
            .arg(&staged)
            .output()
            .map_err(|e| format!("Couldn't copy updated app bundle: {e}"))?;
        if !ditto.status.success() {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(format!("Couldn't copy app bundle: {}", String::from_utf8_lossy(&ditto.stderr).trim()));
        }
        // Strip quarantine so Gatekeeper does not block relaunching the newly replaced bundle.
        let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&staged).status();
        if let Err(e) = std::fs::rename(bundle, &backup) {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(format!("Couldn't replace installed app: {e}"));
        }
        if let Err(e) = std::fs::rename(&staged, bundle) {
            let _ = std::fs::rename(&backup, bundle);
            let _ = std::fs::remove_dir_all(&staged);
            return Err(format!("Couldn't move new app into place: {e}"));
        }
        let _ = std::fs::remove_dir_all(&backup);
        Ok(())
    })();

    let _ = Command::new("hdiutil").arg("detach").arg(&mount_dir).arg("-quiet").status();
    let _ = std::fs::remove_dir(&mount_dir);
    result
}

#[cfg(target_os = "linux")]
fn try_pkexec_package_install(downloaded: &Path, target: UpdateTarget) -> Option<Result<(), String>> {
    let in_path = |bin: &str| {
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|dir| dir.join(bin).is_file()))
            .unwrap_or(false)
    };
    if !in_path("pkexec") {
        return None;
    }
    let mut cmd = Command::new("pkexec");
    match target {
        UpdateTarget::LinuxDeb if in_path("apt-get") => {
            cmd.args(["apt-get", "install", "-y", "--allow-downgrades"]).arg(downloaded);
        }
        UpdateTarget::LinuxDeb if in_path("dpkg") => {
            cmd.args(["dpkg", "-i"]).arg(downloaded);
        }
        UpdateTarget::LinuxRpm if in_path("dnf") => {
            cmd.args(["dnf", "install", "-y"]).arg(downloaded);
        }
        UpdateTarget::LinuxRpm if in_path("rpm") => {
            cmd.args(["rpm", "-Uvh"]).arg(downloaded);
        }
        UpdateTarget::LinuxArch if in_path("pacman") => {
            cmd.args(["pacman", "-U", "--noconfirm"]).arg(downloaded);
        }
        _ => return None,
    }
    match cmd.status() {
        Ok(st) if st.success() => Some(Ok(())),
        Ok(st) if st.code() == Some(126) => Some(Err(CANCELLED.into())),
        _ => None,
    }
}

/// Applies or opens a downloaded update and returns how the app should finish updating.
pub fn apply_update(downloaded: &Path, target: UpdateTarget) -> Result<AppliedUpdate, String> {
    match target {
        UpdateTarget::LinuxBin => {
            let exe = std::env::current_exe().map_err(|e| format!("Couldn't locate current binary: {e}"))?;
            match swap_unix_binary(downloaded, &exe) {
                Ok(()) => {
                    let _ = std::fs::remove_file(downloaded);
                    Ok(AppliedUpdate {
                        restart_needed: true,
                        exit_immediately: false,
                        relaunch_path: Some(exe),
                        note: "Restarting Holo Manga...".into(),
                    })
                }
                Err(_) => {
                    let target_path = downloaded.parent().unwrap_or(downloaded);
                    open_path(target_path)?;
                    Ok(AppliedUpdate {
                        restart_needed: false,
                        exit_immediately: false,
                        relaunch_path: None,
                        note: "Update downloaded — opened folder to install manually".into(),
                    })
                }
            }
        }
        UpdateTarget::LinuxDeb | UpdateTarget::LinuxRpm | UpdateTarget::LinuxArch => {
            #[cfg(target_os = "linux")]
            {
                let exe = std::env::current_exe().ok();
                if let Some(res) = try_pkexec_package_install(downloaded, target) {
                    res?;
                    let _ = std::fs::remove_file(downloaded);
                    return Ok(AppliedUpdate {
                        restart_needed: true,
                        exit_immediately: false,
                        relaunch_path: exe,
                        note: "Restarting Holo Manga...".into(),
                    });
                }
            }
            if open_path(downloaded).is_err()
                && let Some(parent) = downloaded.parent()
            {
                open_path(parent)?;
            }
            Ok(AppliedUpdate {
                restart_needed: false,
                exit_immediately: false,
                relaunch_path: None,
                note: "Opened package installer — finish installing the update there".into(),
            })
        }
        UpdateTarget::LinuxFlatpak => {
            if open_path(downloaded).is_err()
                && let Some(parent) = downloaded.parent()
            {
                open_path(parent)?;
            }
            Ok(AppliedUpdate {
                restart_needed: false,
                exit_immediately: false,
                relaunch_path: None,
                note: "Opened Flatpak bundle — finish installing the update in Software/Discover".into(),
            })
        }
        UpdateTarget::WindowsX64 => {
            #[cfg(windows)]
            {
                let exe = std::env::current_exe().map_err(|e| format!("Couldn't locate current executable: {e}"))?;
                if swap_windows_binary(downloaded, &exe).is_ok() {
                    let _ = std::fs::remove_file(downloaded);
                    return Ok(AppliedUpdate {
                        restart_needed: true,
                        exit_immediately: false,
                        relaunch_path: Some(exe),
                        note: "Restarting Holo Manga...".into(),
                    });
                }
            }
            open_path(downloaded.parent().unwrap_or(downloaded))?;
            Ok(AppliedUpdate {
                restart_needed: false,
                exit_immediately: false,
                relaunch_path: None,
                note: "Update downloaded — run the new executable to finish".into(),
            })
        }
        UpdateTarget::WindowsSetup => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = Command::new(downloaded);
                cmd.args(["/S", "/RELAUNCH"]);
                if let Ok(exe) = std::env::current_exe()
                    && let Some(dir) = exe.parent()
                {
                    // NSIS requires `/D=<dir>` to be the last parameter and unquoted.
                    cmd.raw_arg(format!("/D={}", dir.display()));
                }
                if cmd.spawn().is_ok() {
                    return Ok(AppliedUpdate {
                        restart_needed: false,
                        exit_immediately: true,
                        relaunch_path: None,
                        note: "Installing update...".into(),
                    });
                }
            }
            if open_path(downloaded).is_err()
                && let Some(parent) = downloaded.parent()
            {
                open_path(parent)?;
            }
            Ok(AppliedUpdate {
                restart_needed: false,
                exit_immediately: false,
                relaunch_path: None,
                note: "Opened installer — finish installing the update there".into(),
            })
        }
        UpdateTarget::MacosArm64 => {
            #[cfg(target_os = "macos")]
            {
                if let Ok(exe) = std::env::current_exe()
                    && let Some(bundle) = enclosing_app_bundle(&exe)
                    && downloaded.extension().and_then(|s| s.to_str()) == Some("dmg")
                    && install_macos_dmg(downloaded, &bundle).is_ok()
                {
                    let _ = std::fs::remove_file(downloaded);
                    return Ok(AppliedUpdate {
                        restart_needed: true,
                        exit_immediately: false,
                        relaunch_path: Some(bundle),
                        note: "Restarting Holo Manga...".into(),
                    });
                }
            }
            open_path(downloaded)?;
            Ok(AppliedUpdate {
                restart_needed: false,
                exit_immediately: false,
                relaunch_path: None,
                note: "Opened disk image — drag Holo Manga to Applications to finish".into(),
            })
        }
        UpdateTarget::AndroidArm64 | UpdateTarget::AndroidLiteArm64 | UpdateTarget::AndroidLiteArmv7 | UpdateTarget::Ios => {
            Err("Unsupported desktop update target".into())
        }
    }
}

pub fn relaunch_at(saved_target: Option<&Path>) -> Result<(), String> {
    let pid = std::process::id();
    let target = match saved_target {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe().map_err(|e| format!("Couldn't locate binary to restart: {e}"))?,
    };
    #[cfg(target_os = "macos")]
    {
        let bundle = if target.extension().and_then(|s| s.to_str()) == Some("app") {
            Some(target.clone())
        } else {
            enclosing_app_bundle(&target)
        };
        if let Some(bundle) = bundle {
            Command::new("sh")
                .args([
                    "-c",
                    "i=0; while kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 80 ]; do sleep 0.1; i=$((i+1)); done; open -n \"$2\"",
                    "_",
                    &pid.to_string(),
                ])
                .arg(&bundle)
                .spawn()
                .map_err(|e| format!("Couldn't relaunch app bundle: {e}"))?;
            return Ok(());
        }
    }
    Command::new(&target)
        .arg(format!("{RELAUNCH_WAIT_PREFIX}{pid}"))
        .spawn()
        .map_err(|e| format!("Couldn't restart Holo Manga: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("holo-update-test-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn spawn_http(routes: Vec<(&'static str, u16, Vec<u8>)>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let expected = routes.len();
        let handle = std::thread::spawn(move || {
            for _ in 0..expected {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
                        break;
                    }
                }
                let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                let (status, body) = routes
                    .iter()
                    .find(|(p, _, _)| *p == path)
                    .map(|(_, s, b)| (*s, b.as_slice()))
                    .unwrap_or((404, b"not found".as_slice()));
                let head = format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
                let _ = stream.flush();
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    #[test]
    fn linux_target_detection_picks_package_only_when_installed_in_system_path() {
        assert_eq!(detect_linux_target(Path::new("/home/user/bin/holo-manga"), false, true, false, false), UpdateTarget::LinuxBin);
        assert_eq!(detect_linux_target(Path::new("/usr/bin/holo-manga"), false, true, false, false), UpdateTarget::LinuxDeb);
        assert_eq!(detect_linux_target(Path::new("/usr/bin/holo-manga"), false, false, true, false), UpdateTarget::LinuxRpm);
        assert_eq!(detect_linux_target(Path::new("/usr/local/bin/holo-manga"), false, false, false, true), UpdateTarget::LinuxArch);
        assert_eq!(detect_linux_target(Path::new("/app/bin/holo-manga"), false, true, false, false), UpdateTarget::LinuxFlatpak);
        assert_eq!(detect_linux_target(Path::new("/home/user/bin/holo-manga"), true, false, false, false), UpdateTarget::LinuxFlatpak);
        assert_eq!(
            enclosing_app_bundle(Path::new("/Applications/Holo Manga.app/Contents/MacOS/holo-desktop")),
            Some(PathBuf::from("/Applications/Holo Manga.app"))
        );
    }

    #[test]
    fn check_release_handles_404_and_valid_json_over_loopback() {
        let json = r###"{
            "tag_name": "v99.0.0",
            "name": "Holo Manga 99.0.0",
            "body": "Release notes",
            "html_url": "https://github.com/holo-collab/holo-manga/releases/tag/v99.0.0",
            "prerelease": false,
            "assets": [
                {
                    "name": "holo-manga-linux-x64",
                    "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v99.0.0/holo-manga-linux-x64",
                    "size": 1234
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v99.0.0/SHA256SUMS.txt",
                    "size": 90
                }
            ]
        }"###;
        let (base, h) = spawn_http(vec![("/missing", 404, Vec::new()), ("/latest", 200, json.as_bytes().to_vec())]);
        let r_missing = check_release_at(&format!("{base}/missing"), false, UpdateTarget::LinuxBin, true).unwrap();
        assert!(r_missing.is_none());
        let r_ok = check_release_at(&format!("{base}/latest"), false, UpdateTarget::LinuxBin, true).unwrap().unwrap();
        assert_eq!(r_ok.version, "99.0.0");
        assert_eq!(r_ok.asset.unwrap().name, "holo-manga-linux-x64");
        h.join().unwrap();
    }

    #[test]
    fn download_verifies_sha256_rejects_mismatch_and_supports_cancel() {
        let tmp = TempDir::new("dl");
        let payload = b"hello-holo-manga-binary-payload".to_vec();
        let sum = hex_lower(&Sha256::digest(&payload));
        let sums_ok = format!("{sum}  holo-manga-linux-x64\n");
        let sums_bad = format!("{}  holo-manga-linux-x64\n", "0".repeat(64));
        let (base, h) = spawn_http(vec![
            ("/bin", 200, payload.clone()),
            ("/sums-ok", 200, sums_ok.into_bytes()),
            ("/bin", 200, payload.clone()),
            ("/sums-bad", 200, sums_bad.into_bytes()),
        ]);

        let stop = Stop::default();
        let mut updates = Vec::new();
        let path = download_and_verify_with(
            &tmp.0,
            &format!("{base}/bin"),
            "holo-manga-linux-x64",
            payload.len() as u64,
            "",
            &format!("{base}/sums-ok"),
            &stop,
            true,
            |d, t| updates.push((d, t)),
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), payload);
        assert_eq!(updates.last().copied(), Some((payload.len() as u64, payload.len() as u64)));

        // Mismatch removes `.part` and rejects.
        let err = download_and_verify_with(
            &tmp.0,
            &format!("{base}/bin"),
            "holo-manga-linux-x64",
            payload.len() as u64,
            "",
            &format!("{base}/sums-bad"),
            &stop,
            true,
            |_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("SHA-256"));
        assert!(!tmp.0.join("holo-manga-linux-x64.part").exists());

        // Pressed stop cancels cleanly.
        stop.press();
        let err = download_and_verify_with(
            &tmp.0,
            &format!("{base}/bin"),
            "holo-manga-linux-x64",
            payload.len() as u64,
            "",
            "",
            &stop,
            true,
            |_, _| {},
        )
        .unwrap_err();
        assert_eq!(err, CANCELLED);
        h.join().unwrap();
    }

    #[test]
    fn unix_binary_swap_moves_old_aside_and_installs_new() {
        let tmp = TempDir::new("swap");
        let exe = tmp.0.join("holo-manga");
        let dl = tmp.0.join("downloaded");
        std::fs::write(&exe, b"old-binary").unwrap();
        std::fs::write(&dl, b"new-binary").unwrap();

        swap_unix_binary(&dl, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new-binary");
        assert_eq!(std::fs::read(suffixed_path(&exe, ".old")).unwrap(), b"old-binary");
        assert!(!suffixed_path(&exe, ".new").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
            assert_ne!(mode & 0o111, 0);
        }
    }

    #[test]
    fn windows_target_distinguishes_installed_and_portable() {
        let tmp = TempDir::new("wintarget");
        let exe = tmp.0.join("Holo Manga.exe");
        std::fs::write(&exe, b"exe").unwrap();
        assert_eq!(detect_windows_target(&exe), UpdateTarget::WindowsX64);
        std::fs::write(tmp.0.join("Uninstall.exe"), b"uninst").unwrap();
        assert_eq!(detect_windows_target(&exe), UpdateTarget::WindowsSetup);
    }

    #[test]
    fn download_resumes_partial_transfer_with_range_and_verifies_full_sha256() {
        let tmp = TempDir::new("resume");
        let payload = b"0123456789abcdef-second-half-of-holo-update-payload".to_vec();
        let split = 16usize;
        let expected_sha = hex_lower(&Sha256::digest(&payload));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload_srv = payload.clone();
        let server = std::thread::spawn(move || {
            // Request 1: advertise full Content-Length, drop connection halfway through.
            {
                let (mut s, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    if line == "\r\n" || line == "\n" {
                        break;
                    }
                    line.clear();
                }
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", payload_srv.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&payload_srv[..split]);
                let _ = s.flush();
            }
            // Request 2: expect Range header and serve remaining bytes with 206 Partial Content.
            {
                let (mut s, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(s.try_clone().unwrap());
                let mut saw_range = false;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with(&format!("range: bytes={split}-")) {
                        saw_range = true;
                    }
                }
                assert!(saw_range, "expected HTTP Range resume header");
                let rem = &payload_srv[split..];
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                    rem.len(),
                    split,
                    payload_srv.len() - 1,
                    payload_srv.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(rem);
                let _ = s.flush();
            }
        });

        let stop = Stop::default();
        let path = download_and_verify_with(
            &tmp.0,
            &format!("http://127.0.0.1:{port}/bin"),
            "holo-manga-linux-x64",
            payload.len() as u64,
            &expected_sha,
            "",
            &stop,
            true,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), payload);
        server.join().unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_dmg_install_swaps_bundle_and_strips_quarantine() {
        let tmp = TempDir::new("macdmg");
        let installed = tmp.0.join("Holo Manga.app");
        let src_dir = tmp.0.join("src");
        let src_app = src_dir.join("Holo Manga.app");
        std::fs::create_dir_all(installed.join("Contents/MacOS")).unwrap();
        std::fs::write(installed.join("Contents/MacOS/holo-desktop"), b"v1").unwrap();
        std::fs::create_dir_all(src_app.join("Contents/MacOS")).unwrap();
        std::fs::write(src_app.join("Contents/MacOS/holo-desktop"), b"v2-updated").unwrap();

        let dmg = tmp.0.join("holo-manga-macos-arm64.dmg");
        let status = Command::new("hdiutil")
            .args(["create", "-volname", "Holo Manga", "-srcfolder"])
            .arg(&src_dir)
            .args(["-ov", "-format", "UDZO"])
            .arg(&dmg)
            .status()
            .unwrap();
        assert!(status.success());
        let _ = Command::new("xattr")
            .args(["-w", "com.apple.quarantine", "0081;00000000;Safari;"])
            .arg(&dmg)
            .status();

        install_macos_dmg(&dmg, &installed).unwrap();
        assert_eq!(std::fs::read(installed.join("Contents/MacOS/holo-desktop")).unwrap(), b"v2-updated");
        assert!(!suffixed_path(&installed, ".old").exists());
        assert!(!suffixed_path(&installed, ".new").exists());
        let q = Command::new("xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&installed)
            .output()
            .unwrap();
        assert!(!q.status.success(), "com.apple.quarantine must be stripped from updated .app");
    }
}
