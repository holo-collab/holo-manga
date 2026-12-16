// Compile reviewed catalogs into static strings for all front ends.
use std::{collections::BTreeMap, env, fs, path::Path};

fn main() {
    let dir = Path::new("../../translations");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut languages =
        String::from("pub const LANGUAGES: &[(&str, &str)] = &[(\"en\", \"English\"),\n");
    let mut lookup =
        String::from("fn lookup(code: &str, key: &str) -> Option<&'static str> { match code {\n");
    let mut native =
        String::from("pub fn native_messages(code: &str) -> &'static str { match code {\n");
    for path in files {
        let code = path.file_stem().unwrap().to_str().unwrap();
        if code == "en" {
            continue;
        }
        assert!(
            code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase()),
            "Invalid language code {code}"
        );
        let mut messages: BTreeMap<String, String> =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let name = messages.remove("@name").expect("Missing @name");
        assert!(!name.trim().is_empty());
        // Native dialogs use the same snapshot as the Rust UI.
        let json = serde_json::to_string(&messages).unwrap();
        native.push_str(&format!("{code:?} => {json:?},\n"));
        languages.push_str(&format!("({code:?}, {name:?}),\n"));
        lookup.push_str(&format!("{code:?} => match key {{\n"));
        for (key, value) in messages {
            if !value.trim().is_empty() {
                lookup.push_str(&format!("{key:?} => Some({value:?}),\n"));
            }
        }
        lookup.push_str("_ => None },\n");
    }
    native.push_str("_ => \"{}\" } }\n");
    let output = format!("{native}{languages}];\n{lookup}_ => None }} }}");
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("languages.rs"),
        output,
    )
    .unwrap();
}
