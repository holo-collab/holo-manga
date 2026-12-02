//! Holo Manga's browser window for sites with a bot check (Cloudflare, DDoS-Guard).
//! The desktop app starts this program when a site first needs it and sends page requests
//! one a line on its input, each `{"id", "url", "headers", "ua"}`. Each answer comes back as
//! one line with the same "id", once the page is past the check, given up on, or closed.
//! The program ends when its input closes.

// A window program on Windows: no console window opens beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use manga_ext_host::window;
use serde_json::Value;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

fn main() {
    let event_loop = window::event_loop();
    let proxy = event_loop.create_proxy();
    let quit = event_loop.create_proxy();
    let handler = window::page_handler(proxy);
    let out = Arc::new(Mutex::new(std::io::stdout()));
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let request: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("holo-browser: not a request: {}", line.chars().take(120).collect::<String>());
                    continue;
                }
            };
            let (handler, out) = (handler.clone(), out.clone());
            // Each page waits on its own: a check can take minutes.
            std::thread::spawn(move || {
                let mut answer = handler("page", &request);
                answer["id"] = request["id"].clone();
                let mut out = out.lock().unwrap();
                let _ = writeln!(out, "{answer}").and_then(|_| out.flush());
            });
        }
        let _ = quit.send_event(window::Ask::Quit);
    });
    window::run(event_loop);
}

