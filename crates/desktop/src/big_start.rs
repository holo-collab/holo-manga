//! Big-screen mode in the computer app: the start-up options, how a Steam Deck's game mode
//! is told, the battery and Wi-Fi shown in the top bar, and the small rules for the window
//! going full screen and coming back. Everything here is a plain function of what it is
//! given, so each rule has a test.

use manga_core::ui::PadEvent;
use std::path::Path;

/// `--big-screen` or `--no-big-screen` on the command line; the last one given wins.
pub fn arg_choice(args: &[String]) -> Option<bool> {
    args.iter().rev().find_map(|a| match a.as_str() {
        "--big-screen" => Some(true),
        "--no-big-screen" => Some(false),
        _ => None,
    })
}

/// A Steam Deck running in game mode. Linux only: game mode is Steam's own session
/// (`SteamGamepadUI` is 1, or the desktop name has gamescope in it) and the machine is a Deck
/// (`SteamDeck` is 1, or the board name is Jupiter or Galileo). Asked of the environment it is
/// given, so it can be tested; not yet tried on a real Deck.
pub fn deck_game_mode(env: &dyn Fn(&str) -> Option<String>, product: Option<&str>) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let game_mode = env("SteamGamepadUI").as_deref() == Some("1") || env("XDG_CURRENT_DESKTOP").is_some_and(|d| d.to_ascii_lowercase().contains("gamescope"));
    let deck = env("SteamDeck").as_deref() == Some("1") || product.is_some_and(|p| matches!(p.trim(), "Jupiter" | "Galileo"));
    game_mode && deck
}

/// The board name of this machine, where Linux keeps it.
pub fn product_name() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/board_name").ok().map(|s| s.trim().to_string())
}

/// The charge of the first battery under `root` (the `power_supply` folder), in percent.
pub fn battery_linux(root: &Path) -> Option<u8> {
    let mut dirs: Vec<_> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().find_map(|d| {
        let kind = std::fs::read_to_string(d.join("type")).ok()?;
        if kind.trim() != "Battery" {
            return None;
        }
        // A pad's or a wireless mouse's battery is listed here too, marked as a device's.
        if std::fs::read_to_string(d.join("scope")).is_ok_and(|s| s.trim() == "Device") {
            return None;
        }
        let n: u32 = std::fs::read_to_string(d.join("capacity")).ok()?.trim().parse().ok()?;
        Some(n.min(100) as u8)
    })
}

/// Whether Wi-Fi is up, from the `net` folder: no wireless adapter at all is `None`.
pub fn wifi_linux(root: &Path) -> Option<bool> {
    let mut dirs: Vec<_> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    let mut seen = false;
    for d in dirs {
        if !d.join("wireless").exists() {
            continue;
        }
        seen = true;
        if std::fs::read_to_string(d.join("operstate")).is_ok_and(|s| s.trim() == "up") {
            return Some(true);
        }
    }
    seen.then_some(false)
}

#[cfg(target_os = "linux")]
pub fn battery() -> Option<u8> {
    battery_linux(Path::new("/sys/class/power_supply"))
}
#[cfg(target_os = "linux")]
pub fn wifi() -> Option<bool> {
    wifi_linux(Path::new("/sys/class/net"))
}

#[cfg(windows)]
pub fn battery() -> Option<u8> {
    #[repr(C)]
    struct PowerStatus {
        ac_line: u8,
        battery_flag: u8,
        battery_percent: u8,
        system_flag: u8,
        life_time: u32,
        full_life_time: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
    }
    let mut s = PowerStatus { ac_line: 0, battery_flag: 0, battery_percent: 255, system_flag: 0, life_time: 0, full_life_time: 0 };
    let ok = unsafe { GetSystemPowerStatus(&mut s) } != 0;
    // Flag 128 means no battery; percent 255 means unknown.
    (ok && s.battery_flag != 128 && s.battery_percent <= 100).then_some(s.battery_percent)
}

/// What the Windows adapter question leaves out: the address lists (unicast 1, anycast 2,
/// multicast 4, DNS servers 8). Only the adapter's type and state are read, which come with
/// every record. (0x10, 0x40 and 0x80 would ask for more: prefixes, WINS and gateways.)
#[cfg_attr(not(windows), allow(dead_code))]
const ADAPTER_QUERY_FLAGS: u32 = 0x1 | 0x2 | 0x4 | 0x8;

#[cfg(windows)]
pub fn wifi() -> Option<bool> {
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut u8, addrs: *mut u8, size: *mut u32) -> u32;
    }
    // Only the 64-bit layout of the adapter record is read: the next pointer at 8, the
    // type (71 is Wi-Fi) at 100 and the state (1 is up) at 104.
    if cfg!(not(target_pointer_width = "64")) {
        return None;
    }
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..3 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(0, ADAPTER_QUERY_FLAGS, std::ptr::null_mut(), buf.as_mut_ptr() as *mut u8, &mut size) };
        match r {
            0 => break,
            111 => continue,
            _ => return None,
        }
    }
    let mut p = buf.as_ptr() as *const u8;
    let mut seen = false;
    while !p.is_null() {
        let (next, kind, state) = unsafe {
            (std::ptr::read_unaligned(p.add(8) as *const *const u8), std::ptr::read_unaligned(p.add(100) as *const u32), std::ptr::read_unaligned(p.add(104) as *const u32))
        };
        if kind == 71 {
            seen = true;
            if state == 1 {
                return Some(true);
            }
        }
        p = next;
    }
    seen.then_some(false)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn battery() -> Option<u8> {
    None
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn wifi() -> Option<bool> {
    None
}

/// Whether the window should be full screen once the mode is switched: on, always; off, only
/// if it was full screen before the mode came on.
pub fn window_after(on: bool, was_full: bool) -> bool {
    on || was_full
}

/// What losing the window's focus sends the big-screen input: every held button lets go.
pub fn on_focus(focused: bool) -> Option<PadEvent> {
    (!focused).then_some(PadEvent::ReleaseAll)
}

/// After every switch of the mode the page's frame is fitted again: leaving the mode must
/// give back the insets and sizes the normal interface had.
pub fn refit(st: &mut manga_core::ui::AppState) {
    st.fit_frame();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn start_up_options() {
        assert_eq!(arg_choice(&args(&[])), None);
        assert_eq!(arg_choice(&args(&["holo", "--other"])), None);
        assert_eq!(arg_choice(&args(&["--big-screen"])), Some(true));
        assert_eq!(arg_choice(&args(&["--no-big-screen"])), Some(false));
        assert_eq!(arg_choice(&args(&["--big-screen", "--no-big-screen"])), Some(false));
        assert_eq!(arg_choice(&args(&["--no-big-screen", "--big-screen"])), Some(true));
    }

    #[test]
    fn the_deck_in_game_mode_is_recognised() {
        let run = |vars: &[(&str, &str)], product: Option<&str>| {
            let m: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            deck_game_mode(&|k| m.get(k).cloned(), product)
        };
        if !cfg!(target_os = "linux") {
            assert!(!run(&[("SteamGamepadUI", "1"), ("SteamDeck", "1")], None));
            return;
        }
        assert!(run(&[("SteamGamepadUI", "1"), ("SteamDeck", "1")], None));
        assert!(run(&[("SteamGamepadUI", "1")], Some("Jupiter")));
        assert!(run(&[("SteamGamepadUI", "1")], Some("Galileo\n")));
        assert!(run(&[("XDG_CURRENT_DESKTOP", "gamescope")], Some("Jupiter")));
        assert!(run(&[("XDG_CURRENT_DESKTOP", "X-Gamescope"), ("SteamDeck", "1")], None));
        // Game mode on some other computer, a Deck on its desktop, and neither.
        assert!(!run(&[("SteamGamepadUI", "1")], Some("PRIME B650")));
        assert!(!run(&[("SteamGamepadUI", "1")], None));
        assert!(!run(&[("SteamDeck", "1"), ("XDG_CURRENT_DESKTOP", "KDE")], Some("Jupiter")));
        assert!(!run(&[("SteamGamepadUI", "0"), ("SteamDeck", "1")], None));
        assert!(!run(&[], None));
    }

    fn pretend(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("holo-big-start-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn put(d: &Path, rel: &str, text: &str) {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn battery_and_wifi_from_a_pretend_sys_folder() {
        let p = pretend("power");
        put(&p, "AC/type", "Mains\n");
        assert_eq!(battery_linux(&p), None);
        put(&p, "BAT0/type", "Battery\n");
        put(&p, "BAT0/capacity", "82\n");
        assert_eq!(battery_linux(&p), Some(82));
        assert_eq!(battery_linux(&p.join("missing")), None);
        let _ = std::fs::remove_dir_all(&p);

        let n = pretend("net");
        put(&n, "eth0/operstate", "up\n");
        assert_eq!(wifi_linux(&n), None);
        put(&n, "wlan0/wireless/status", "0\n");
        put(&n, "wlan0/operstate", "down\n");
        assert_eq!(wifi_linux(&n), Some(false));
        put(&n, "wlan0/operstate", "up\n");
        assert_eq!(wifi_linux(&n), Some(true));
        let _ = std::fs::remove_dir_all(&n);
    }

    #[test]
    fn a_controllers_or_mouses_battery_is_not_the_computers() {
        let p = pretend("power_device");
        // A pad's battery sorts first and says it belongs to a device; the computer's own follows.
        put(&p, "hidpp_battery_0/type", "Battery\n");
        put(&p, "hidpp_battery_0/scope", "Device\n");
        put(&p, "hidpp_battery_0/capacity", "15\n");
        put(&p, "ps-controller-battery-aa/type", "Battery\n");
        put(&p, "ps-controller-battery-aa/scope", "Device\n");
        put(&p, "ps-controller-battery-aa/capacity", "40\n");
        assert_eq!(battery_linux(&p), None, "only device batteries: the computer has none");
        put(&p, "macbook/type", "Battery\n");
        put(&p, "macbook/scope", "System\n");
        put(&p, "macbook/capacity", "82\n");
        assert_eq!(battery_linux(&p), Some(82));
        // A battery with no scope file counts as the computer's (as before).
        put(&p, "BAT1/type", "Battery\n");
        put(&p, "BAT1/capacity", "70\n");
        let only = pretend("power_noscope");
        put(&only, "BAT0/type", "Battery\n");
        put(&only, "BAT0/capacity", "55\n");
        assert_eq!(battery_linux(&only), Some(55));
        let _ = std::fs::remove_dir_all(&p);
        let _ = std::fs::remove_dir_all(&only);
    }

    #[test]
    fn the_windows_wifi_question_asks_for_less_not_more() {
        // Only the "skip" bits (1 to 8): none of the "include" bits (prefixes, WINS, gateways).
        assert_eq!(ADAPTER_QUERY_FLAGS & 0xF0, 0);
        assert_eq!(ADAPTER_QUERY_FLAGS, 0xF);
    }

    #[test]
    fn the_window_goes_back_as_it_was() {
        assert!(window_after(true, false));
        assert!(window_after(true, true));
        assert!(window_after(false, true));
        assert!(!window_after(false, false));
    }

    #[test]
    fn focus_lost_sends_release_all() {
        assert_eq!(on_focus(false), Some(PadEvent::ReleaseAll));
        assert_eq!(on_focus(true), None);
    }

    #[test]
    fn leaving_the_mode_gives_back_the_insets_and_sizes() {
        use manga_core::db::MangaDb;
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = manga_core::ui::AppState::new(1.0);
        st.desktop = true;
        st.set_window_width(1280.0);
        st.height = 800.0;
        st.top_ins = 6.0;
        st.fit_frame();
        let before = (st.width, st.top_ins, st.density, st.window_width, st.height);
        st.set_big_screen(true, true, &db);
        refit(&mut st);
        st.set_big_screen(false, true, &db);
        refit(&mut st);
        assert_eq!((st.width, st.top_ins, st.density, st.window_width, st.height), before);
    }
}
