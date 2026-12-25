[← Back to README](../README.md)

# Interface Languages

Desktop, Android, and iOS offer language selection during setup and at **More → Settings → Appearance → App language**.
The app follows the device language by default. **7 interface languages** are bundled offline:

- **English** (`en`)
- **Bahasa Indonesia** (`id`)
- **Español** (`es`)
- **简体中文** (`zh`)
- **한국어** (`ko`)
- **日本語** (`ja`)
- **हिन्दी** (`hi`)

This setting changes the app UI only and leaves manga translation targets and extension language filters unchanged.

Contribute through [holo-translations](https://github.com/holo-collab/holo-translations) or read [translations/README.md](../translations/README.md).
Maintainers can sync reviewed catalogs from the app checkout:

```sh
git clone https://github.com/holo-collab/holo-translations.git ../holo-translations

# After adding UI messages, update both English templates.
python3 tools/translations.py export
python3 tools/translations.py export ../holo-translations/translations

# After reviewing a translation revision, validate and copy its catalogs into the app.
python3 tools/translations.py import ../holo-translations/translations
python3 tools/translations.py check
cargo test -p manga-core --lib i18n::
```

Commit the JSON changes with the reviewed translation revision in the commit message.
Import keeps existing languages omitted from the checkout. Remove retired catalogs explicitly.
Cargo discovers language files at build time. Builds need neither Python nor a network connection to read the bundled translations.

For new UI messages use `st.tr("English text")` before measuring or drawing the label.
The exporter recognizes literal calls and selected groups of enum labels. Check the generated diff when adding indirect labels. Keep action identifiers, user content and extension data out of the catalog.
