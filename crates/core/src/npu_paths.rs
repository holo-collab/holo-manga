//! Where the neural-unit runtime lives, kept apart from the upscale engine so
//! the render worker can compare paths without ever waiting on the engine lock
//! (which the upscale thread holds for a whole GPU load).

use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NpuPaths {
    pub native_lib_dir: String,
    pub npu_lib_dir: String,
    pub cache_dir: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PathsChange {
    /// No paths were known before: build the engine, nothing to reload.
    First,
    /// Same paths as before: do nothing.
    Same,
    /// Different paths: queue a reload on the upscale thread.
    Changed,
}

#[derive(Default)]
pub struct PathsHolder {
    current: Mutex<Option<NpuPaths>>,
}

impl PathsHolder {
    pub const fn new() -> Self {
        Self { current: Mutex::new(None) }
    }

    /// Stores `paths` and says how they compare with the previous ones.
    /// Only ever holds its own tiny lock, never across a load.
    pub fn set(&self, paths: NpuPaths) -> PathsChange {
        let mut cur = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let change = match cur.as_ref() {
            None => PathsChange::First,
            Some(old) if *old == paths => PathsChange::Same,
            Some(_) => PathsChange::Changed,
        };
        if change != PathsChange::Same {
            *cur = Some(paths);
        }
        change
    }

    pub fn get(&self) -> Option<NpuPaths> {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(d: &str) -> NpuPaths {
        NpuPaths { native_lib_dir: format!("/n/{d}"), npu_lib_dir: format!("/q/{d}"), cache_dir: format!("/c/{d}") }
    }

    #[test]
    fn first_then_same_then_changed() {
        let h = PathsHolder::new();
        assert_eq!(h.set(p("one")), PathsChange::First);
        assert_eq!(h.set(p("one")), PathsChange::Same);
        assert_eq!(h.set(p("two")), PathsChange::Changed);
        assert_eq!(h.get(), Some(p("two")));
        assert_eq!(h.set(p("two")), PathsChange::Same);
    }

    #[test]
    fn each_path_counts_as_a_change() {
        let h = PathsHolder::new();
        h.set(p("a"));
        let mut x = p("a");
        x.cache_dir = "/c/other".into();
        assert_eq!(h.set(x), PathsChange::Changed);
    }

    #[test]
    fn set_does_not_wait_while_another_lock_is_held() {
        // The engine lock lives elsewhere; this holder must answer at once.
        let engine_lock = Mutex::new(());
        let _held = engine_lock.lock().unwrap();
        let h = PathsHolder::new();
        h.set(p("a"));
        assert_eq!(h.set(p("a")), PathsChange::Same);
    }
}
