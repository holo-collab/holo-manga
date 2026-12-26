//! Host interface, runtime limits, and runner trait for JavaScript extension modules.

/// What a running module may ask of the app. Each call happens on the module's worker thread
/// while the JS runner is executing.
pub trait Imports {
    /// Sends a request (the module's encoding, see `net`); the answer's length, or -1.
    fn http(&mut self, req: &[u8]) -> i32;
    /// Copies the last answer (of http, pref_get or next_cmd) into [dst]; false if it doesn't fit.
    fn take(&mut self, dst: &mut [u8]) -> bool;
    /// A saved setting's length (taken with [take]), or -1 when there is none.
    fn pref_get(&mut self, key: &[u8]) -> i32;
    /// Saves a setting; None removes it.
    fn pref_set(&mut self, key: &[u8], value: Option<&[u8]>);
    /// Runs a script for the module (see `js`); the answer's length (taken with [take]). A host that
    /// has no engine answers with an error object, never -1, so the module sees a script error.
    fn js_eval(&mut self, _req: &[u8]) -> i32 {
        -1
    }
    /// Performs a host-side image decode/blit/encode call (see `img`); answer length (taken with [take]), or -1.
    fn img(&mut self, _req: &[u8]) -> i32 {
        -1
    }
    /// Fills [dst] with cryptographically random bytes; 0 on success, -1 if unavailable.
    fn random(&mut self, dst: &mut [u8]) -> i32 {
        if getrandom::getrandom(dst).is_ok() { 0 } else { -1 }
    }
    fn log(&mut self, msg: &[u8]);
    fn now_ms(&mut self) -> i64;
    fn sleep_ms(&mut self, ms: i32);
    /// Waits for the next command; its length (taken with [take]), or -1 to end the module.
    fn next_cmd(&mut self) -> i32;
    /// The answer to the command last given.
    fn result(&mut self, data: &[u8]);

    /// Parses HTML bytes into a host-managed native DOM arena; returns `doc_id >= 0`, or `-1`.
    fn html_parse(&mut self, _input: &[u8], _base_uri: &str, _flags: i32) -> i32 {
        -1
    }
    /// Runs an integer-returning DOM/CSS op (`-1` = null/not found, `-2` = unsupported/fallback).
    fn html_int(&mut self, _doc: i32, _node: i32, _op: i32, _arg: &str) -> i32 {
        -2
    }
    /// Runs a node-list DOM/CSS op (`None` = unsupported/fallback).
    fn html_ids(&mut self, _doc: i32, _nodes: &[i32], _op: i32, _arg: &str) -> Option<Vec<i32>> {
        None
    }
    /// Runs a string-returning DOM op (`None` = null or unsupported/fallback).
    fn html_str(&mut self, _doc: i32, _node: i32, _op: i32, _arg1: &str, _arg2: &str) -> Option<String> {
        None
    }
}

/// How much the module may use.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The module's own memory ceiling, in bytes.
    pub memory: u64,
    /// The VM value stack ceiling, in bytes.
    pub stack: u32,
    /// Work budget per command (used by QuickJS interrupt budgeting; 0 = unlimited).
    pub gas: u64,
}

/// Default per-command work limit.
pub const DEFAULT_GAS: u64 = 1_000_000_000_000;

impl Default for Limits {
    fn default() -> Self {
        Limits { memory: 128 << 20, stack: 4 << 20, gas: DEFAULT_GAS }
    }
}

/// How a module's run ended.
#[derive(Debug)]
pub struct Ended {
    /// None when it ended by itself; else the error or limit reason.
    pub error: Option<String>,
    /// The module memory in use at the end, in bytes.
    pub memory: u64,
    /// Peak per-command work units observed (0 when unmeasured).
    pub gas_peak: u64,
}

/// Runs a JavaScript-compiled extension module (QuickJS or Apple JavaScriptCore)
/// using [Imports].
pub trait JsModuleRunner: Send + Sync {
    fn run(&self, script: &str, name: &str, limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String>;

    /// Like [`Self::run`], with an optional on-disk bytecode cache path for engines that support
    /// precompiled script serialization (QuickJS `.qjsb`).
    fn run_cached(
        &self,
        script: &str,
        name: &str,
        cache_path: Option<&std::path::Path>,
        limits: Limits,
        imports: &mut dyn Imports,
    ) -> Result<Ended, String> {
        let _ = cache_path;
        self.run(script, name, limits, imports)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host whose clock never moves, so that anything seeded from the clock repeats.
    #[derive(Default)]
    struct FrozenClock {
        clock_reads: u32,
    }

    impl Imports for FrozenClock {
        fn http(&mut self, _: &[u8]) -> i32 { -1 }
        fn take(&mut self, _: &mut [u8]) -> bool { false }
        fn pref_get(&mut self, _: &[u8]) -> i32 { -1 }
        fn pref_set(&mut self, _: &[u8], _: Option<&[u8]>) {}
        fn log(&mut self, _: &[u8]) {}
        fn now_ms(&mut self) -> i64 {
            self.clock_reads += 1;
            1_700_000_000_000
        }
        fn sleep_ms(&mut self, _: i32) {}
        fn next_cmd(&mut self) -> i32 { -1 }
        fn result(&mut self, _: &[u8]) {}
    }

    #[test]
    fn random_bytes_do_not_come_from_the_clock() {
        let mut host = FrozenClock::default();
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        assert_eq!(host.random(&mut a), 0);
        assert_eq!(host.random(&mut b), 0);
        assert_eq!(host.clock_reads, 0, "the random bytes must not come from the clock");
        assert_ne!(a, b, "two runs gave the same random bytes");
        assert!(a.iter().any(|&x| x != 0) && a.iter().collect::<std::collections::HashSet<_>>().len() > 8, "bytes look unspread: {a:?}");
    }
}
