//! Add-ons: the extra files the app fetches after it is installed (not chapters, episodes or
//! extensions). This is the one place that says which add-on a feature needs; drawing, taps
//! and the hosts all ask it, so a greyed choice and the click on it never disagree.

/// One download the Add-ons page manages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Addon {
    /// NVIDIA's video libraries for RTX upscaling, RTX HDR and RTX frame generation
    /// (a computer with an NVIDIA card).
    NvidiaRtx,
    /// Qualcomm's AI chip runtime (a phone with a Snapdragon chip).
    QualcommAi,
    /// The models that find and read the text on a page, for translation.
    TranslationPack,
}

impl Addon {
    pub const ALL: [Addon; 3] = [Addon::NvidiaRtx, Addon::QualcommAi, Addon::TranslationPack];

    /// The row's name.
    pub fn name(self) -> &'static str {
        match self {
            Addon::NvidiaRtx => "NVIDIA RTX video files",
            Addon::QualcommAi => "Qualcomm AI chip files",
            Addon::TranslationPack => "Translation pack",
        }
    }

    /// The name inside a sentence.
    pub fn short(self) -> &'static str {
        match self {
            Addon::NvidiaRtx => "NVIDIA's RTX video files",
            Addon::QualcommAi => "Qualcomm's AI chip files",
            Addon::TranslationPack => "the translation pack",
        }
    }

    /// One plain line on what it is for.
    pub fn what(self) -> &'static str {
        match self {
            Addon::NvidiaRtx => "For RTX upscaling of video and pages, RTX HDR and smooth motion.",
            Addon::QualcommAi => "Runs sharpening and translation on the AI chip, which is faster.",
            Addon::TranslationPack => "Finds and reads the text on manga pages so a chapter can be translated.",
        }
    }

    /// The line under a feature that cannot be used yet.
    pub fn needs_line(self) -> String {
        match self {
            Addon::NvidiaRtx | Addon::QualcommAi => format!("Needs {}. Get them in Add-ons.", self.short()),
            Addon::TranslationPack => "Needs the translation pack. Get it in Add-ons.".to_string(),
        }
    }

    /// What Delete asks before it deletes: a title, then what will stop working.
    pub fn delete_question(self) -> (String, &'static str) {
        let title = format!("Delete {}?", self.short());
        let text = match self {
            Addon::NvidiaRtx => "RTX upscaling, RTX HDR and RTX frame generation will stop working until you download them again.",
            Addon::QualcommAi => "Sharpening and translation use the graphics chip until you download them again.",
            Addon::TranslationPack => "Translating chapters will stop working until you download it again.",
        };
        (title, text)
    }

    /// A short word for the phone's side of the link.
    pub fn code(self) -> &'static str {
        match self {
            Addon::NvidiaRtx => "nvidia",
            Addon::QualcommAi => "qualcomm",
            Addon::TranslationPack => "translate",
        }
    }

    pub fn from_code(code: &str) -> Option<Addon> {
        Addon::ALL.into_iter().find(|a| a.code() == code)
    }
}

/// Something a person can choose that needs an add-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// NVIDIA RTX as the video upscaler.
    RtxUpscaler,
    /// NVIDIA RTX frame generation for smooth motion.
    RtxFrames,
    /// RTX HDR for video.
    RtxHdr,
    /// NVIDIA RTX to sharpen manga pages.
    RtxPages,
    /// Translating a chapter.
    Translate,
}

impl Feature {
    /// The add-on the feature needs.
    pub fn addon(self) -> Addon {
        match self {
            Feature::RtxUpscaler | Feature::RtxFrames | Feature::RtxHdr | Feature::RtxPages => Addon::NvidiaRtx,
            Feature::Translate => Addon::TranslationPack,
        }
    }
}

/// What is going on with an add-on's download right now (it is "ready" or "missing" by the
/// files themselves).
#[derive(Clone, Debug, PartialEq)]
pub enum AddonRun {
    Downloading { done: u64, total: u64 },
    /// It stopped, and why.
    Failed(String),
}

/// What a row shows.
#[derive(Clone, Debug, PartialEq)]
pub enum AddonState {
    Missing,
    Downloading { done: u64, total: u64 },
    Failed(String),
    Ready { bytes: u64 },
}

/// A button on an add-on's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonButton {
    Download,
    Cancel,
    TryAgain,
    Delete,
}

impl AddonButton {
    pub fn label(self) -> &'static str {
        match self {
            AddonButton::Download => "Download",
            AddonButton::Cancel => "Cancel",
            AddonButton::TryAgain => "Try again",
            AddonButton::Delete => "Delete",
        }
    }
}

impl AddonState {
    /// The buttons a row in this state has.
    pub fn buttons(&self) -> Vec<AddonButton> {
        match self {
            AddonState::Missing => vec![AddonButton::Download],
            AddonState::Downloading { .. } => vec![AddonButton::Cancel],
            AddonState::Failed(_) => vec![AddonButton::TryAgain],
            AddonState::Ready { .. } => vec![AddonButton::Delete],
        }
    }
}

/// How far along, 0 to 1 (0 until the total is known).
pub fn share(done: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { (done as f64 / total as f64).clamp(0.0, 1.0) as f32 }
}

/// "436 MB", "1.2 GB", "820 KB": a size in the words people use (powers of ten, as stores do).
pub fn size_words(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{} MB", (bytes as f64 / 1e6).round() as u64)
    } else if bytes >= 1_000 {
        format!("{} KB", (bytes as f64 / 1e3).round() as u64)
    } else {
        format!("{bytes} bytes")
    }
}

/// "123 of 436 MB": both numbers in the total's unit, so they read together.
pub fn progress_words(done: u64, total: u64) -> String {
    if total == 0 {
        return format!("{} so far", size_words(done));
    }
    if total >= 1_000_000_000 {
        return format!("{:.1} of {:.1} GB", done as f64 / 1e9, total as f64 / 1e9);
    }
    if total >= 1_000_000 {
        return format!("{} of {} MB", (done as f64 / 1e6).round() as u64, (total as f64 / 1e6).round() as u64);
    }
    format!("{} of {}", size_words(done), size_words(total))
}

/// One file of the translation pack, as the host knows it. `langs` is empty for the files
/// every language needs.
#[derive(Clone, Debug, PartialEq)]
pub struct PackPart {
    pub name: String,
    pub bytes: u64,
    pub langs: Vec<String>,
}

/// The pack's files as the phone's Kotlin side lists them: `name,bytes,lang|lang;...`, the
/// languages empty for the files every language needs. A part that cannot be read is skipped.
pub fn pack_parts_from_spec(spec: &str) -> Vec<PackPart> {
    spec.split(';')
        .filter_map(|part| {
            let mut f = part.split(',');
            let (name, bytes, langs) = (f.next()?.trim(), f.next()?.trim().parse::<u64>().ok()?, f.next().unwrap_or(""));
            (!name.is_empty()).then(|| PackPart { name: name.to_string(), bytes, langs: langs.split('|').map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect() })
        })
        .collect()
}

/// What downloading the pack for `langs` ("ja,ko") costs: each file once.
pub fn pack_bytes(parts: &[PackPart], langs: &str) -> u64 {
    let want: Vec<&str> = langs.split(',').map(str::trim).filter(|l| !l.is_empty()).collect();
    parts.iter().filter(|p| p.langs.is_empty() || p.langs.iter().any(|l| want.contains(&l.as_str()))).map(|p| p.bytes).sum()
}

/// The size of NVIDIA's package where this program runs, in MB (as NVIDIA lists it).
pub const fn nvidia_mb() -> u32 {
    if cfg!(windows) { 436 } else { 443 }
}

/// Everything about add-ons the app keeps between screens.
#[derive(Debug, Default)]
pub struct AddonsState {
    /// Downloads going on, or stopped with a reason (not listed: nothing happening).
    pub runs: Vec<(Addon, AddonRun)>,
    /// What each ready add-on takes on disk, as the host measured it.
    pub disk: std::collections::HashMap<Addon, u64>,
    /// The pack's files, from the host (sizes differ by platform).
    pub pack_parts: Vec<PackPart>,
    /// This phone has a Snapdragon chip the Qualcomm files work with.
    pub qualcomm_chip: bool,
    /// Delete was pressed on this add-on: the question is up.
    pub asking_delete: Option<Addon>,
    /// Qualcomm's download size in bytes, from the host (0 until known).
    pub qualcomm_bytes: u64,
}

impl AddonsState {
    pub fn run(&self, a: Addon) -> Option<&AddonRun> {
        self.runs.iter().find(|(x, _)| *x == a).map(|(_, r)| r)
    }

    pub fn set_run(&mut self, a: Addon, run: AddonRun) {
        match self.runs.iter_mut().find(|(x, _)| *x == a) {
            Some(slot) => slot.1 = run,
            None => self.runs.push((a, run)),
        }
    }

    pub fn clear_run(&mut self, a: Addon) {
        self.runs.retain(|(x, _)| *x != a);
    }
}
