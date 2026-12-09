//! For tests here and in the app: a small module that speaks the command protocol but knows
//! nothing. It sends every command to the web as `fake://<command>` and answers with the body
//! that comes back (a test's network plays the extension; answers without headers). A command
//! ending in `!` hits `unreachable`; one ending in `+` takes memory a megabyte at a time until
//! refused, then traps, as a runtime out of memory would; one ending in `~` loops for ever
//! without asking the app for anything; one ending in `@` keeps sending requests until one
//! fails. A failed request is answered with
//! [OFFLINE].

pub const OFFLINE: &str = "ERROR java.io.IOException: offline";

/// The module's text format, with [pages] of memory to begin with.
pub fn fake_module_wat(pages: u32) -> String {
    format!(
        r#"(module
  (import "holo" "next_cmd" (func $next (result i32)))
  (import "holo" "take" (func $take (param i32 i32)))
  (import "holo" "result" (func $result (param i32 i32)))
  (import "holo" "http" (func $http (param i32 i32) (result i32)))
  (memory (export "memory") {pages})
  (data (i32.const 0) "GET\0afake://")
  (data (i32.const 2048) "{OFFLINE}")
  (func (export "_start")
    (local $n i32) (local $end i32) (local $r i32) (local $i i32) (local $nl i32)
    (block $done
      (loop $cmds
        (local.set $n (call $next))
        (br_if $done (i32.lt_s (local.get $n) (i32.const 0)))
        (call $take (i32.const 11) (local.get $n))
        (local.set $end (i32.add (i32.const 11) (local.get $n)))
        ;; a command ending in "!" traps
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 33)) (then unreachable))
        ;; one ending in "~" spins
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 126))
          (then (loop $spin (br $spin))))
        ;; one ending in "@" asks the app for the same thing until a request fails
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 64))
          (then
            (i32.store8 (local.get $end) (i32.const 10))
            (i32.store8 (i32.add (local.get $end) (i32.const 1)) (i32.const 48))
            (i32.store8 (i32.add (local.get $end) (i32.const 2)) (i32.const 10))
            (i32.store8 (i32.add (local.get $end) (i32.const 3)) (i32.const 48))
            (i32.store8 (i32.add (local.get $end) (i32.const 4)) (i32.const 10))
            (loop $again
              (local.set $r (call $http (i32.const 0) (i32.add (local.get $end) (i32.const 5))))
              (br_if $again (i32.ge_s (local.get $r) (i32.const 0))))))
        ;; one ending in "+" takes memory until refused
        (if (i32.eq (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 43))
          (then
            (loop $g (br_if $g (i32.ne (memory.grow (i32.const 16)) (i32.const -1))))
            unreachable))
        ;; the request: "GET\nfake://<command>\n0\n0\n"
        (i32.store8 (local.get $end) (i32.const 10))
        (i32.store8 (i32.add (local.get $end) (i32.const 1)) (i32.const 48))
        (i32.store8 (i32.add (local.get $end) (i32.const 2)) (i32.const 10))
        (i32.store8 (i32.add (local.get $end) (i32.const 3)) (i32.const 48))
        (i32.store8 (i32.add (local.get $end) (i32.const 4)) (i32.const 10))
        (local.set $r (call $http (i32.const 0) (i32.add (local.get $end) (i32.const 5))))
        (if (i32.lt_s (local.get $r) (i32.const 0))
          (then (call $result (i32.const 2048) (i32.const {offline_len})))
          (else
            (call $take (i32.const 4096) (local.get $r))
            ;; no headers: the body starts after five line ends
            (local.set $i (i32.const 4096))
            (local.set $nl (i32.const 0))
            (block $found
              (loop $scan
                (if (i32.eq (i32.load8_u (local.get $i)) (i32.const 10))
                  (then (local.set $nl (i32.add (local.get $nl) (i32.const 1)))))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br_if $found (i32.eq (local.get $nl) (i32.const 5)))
                (br $scan)))
            (call $result (local.get $i) (i32.sub (i32.add (i32.const 4096) (local.get $r)) (local.get $i)))))
        (br $cmds)))))
"#,
        offline_len = OFFLINE.len()
    )
}

/// A module that hands every command to the app's script call (`holo.js_eval`) as the request and
/// answers with what comes back, so a test sees exactly what a module would.
pub fn js_module_wat() -> &'static str {
    r#"(module
  (import "holo" "next_cmd" (func $next (result i32)))
  (import "holo" "take" (func $take (param i32 i32)))
  (import "holo" "result" (func $result (param i32 i32)))
  (import "holo" "http" (func (param i32 i32) (result i32)))
  (import "holo" "js_eval" (func $js (param i32 i32) (result i32)))
  (memory (export "memory") 40)
  (data (i32.const 0) "OK\0a")
  (func (export "_start")
    (local $n i32) (local $r i32)
    (block $done
      (loop $cmds
        (local.set $n (call $next))
        (br_if $done (i32.lt_s (local.get $n) (i32.const 0)))
        (call $take (i32.const 1024) (local.get $n))
        (local.set $r (call $js (i32.const 1024) (local.get $n)))
        (call $take (i32.const 3) (local.get $r))
        (call $result (i32.const 0) (i32.add (local.get $r) (i32.const 3)))
        (br $cmds)))))
"#
}
