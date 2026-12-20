// Reads the app's client secrets at build time and writes them into the program scrambled.
//
// The secrets are NOT in the source or in git. They come from a small text file whose path is
// in the environment variable HOLO_TRACKER_SECRETS. If the variable or the file is missing, the
// build still works with empty secrets, and a site that needs a secret is simply not offered.
//
// The file is lines of `name=value` (blank lines and lines starting with # are skipped; unknown
// names are ignored). The accepted names are:
//
//   bangumi_phone_id      bangumi_phone_secret      bangumi_desktop_id      bangumi_desktop_secret
//   shikimori_phone_id    shikimori_phone_secret    shikimori_desktop_id    shikimori_desktop_secret
//   hikka_phone_id        hikka_phone_secret        hikka_desktop_id        hikka_desktop_secret
//   kitsu_secret
//   mangabaka_id          comick_id        (public clients: an id and no secret)
//
// A site's id and secret count as a pair only when both are given. If only one platform's pair is
// given, both platforms use it. Ids are public names and are written as they are; secrets are
// scrambled with a fresh random key for every build (the key sits in its own constant), so the
// secret's plain letters appear nowhere in the built program. The secrets are never printed.
//
// The program also holds one line, `HOLO-TRACKERS;phone:...;desktop:...;END`, naming each site
// and whether this build has what it needs (yes or no, never a value). tools/check-tracker-table.sh
// reads it out of the built file and refuses a build that hides sites.

#[path = "src/scramble.rs"]
mod scramble;

fn main() {
    println!("cargo:rerun-if-env-changed=HOLO_TRACKER_SECRETS");
    println!("cargo:rerun-if-env-changed=HOLO_META_PROXY_URL");
    println!("cargo:rerun-if-env-changed=HOLO_META_PROXY_KEY");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/scramble.rs");
    let text = match std::env::var("HOLO_TRACKER_SECRETS") {
        Ok(path) if !path.is_empty() => {
            println!("cargo:rerun-if-changed={path}");
            std::fs::read_to_string(&path).unwrap_or_else(|e| {
                // Not silent: a build that can't read the file hides most tracker sites.
                println!("cargo:warning=HOLO_TRACKER_SECRETS names a file that can't be read ({e}): the build holds no tracker secrets");
                String::new()
            })
        }
        _ => {
            println!("cargo:warning=HOLO_TRACKER_SECRETS is not set: the build holds no tracker secrets and hides most tracker sites");
            String::new()
        }
    };
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).expect("no random numbers for the build key");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("secrets.rs");
    std::fs::write(out, scramble::generate(&text, &key)).expect("could not write the secrets file");
}
