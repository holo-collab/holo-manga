# Translate Holo Manga

The desktop, Android and iOS apps share these interface messages. Choose a language during setup or go to **More → Settings → Appearance → App language** to try a language.
**System default** follows the device. You can pick English at any time.

## Contribute a translation

Edit your language’s JSON file in the [translations folder](https://github.com/holo-collab/holo-translations/tree/main/translations) and open a pull request. Leave the English template unchanged. For a new language,
create a file named with its lowercase two-letter language code. For example,
`es.json` can start with just these messages.

```json
{
  "@name": "Español",
  "Library": "Biblioteca",
  "App language": "Idioma de la aplicación",
  "Step {step} of {total}": "Paso {step} de {total}"
}
```

- Use the language's own name for `@name`. It appears in the language picker.
- Copy keys exactly from [en.json](en.json). Translate the values only.
- Omit unfinished entries. Each missing message appears in English.
- Keep placeholders such as `{step}` and `{total}` intact. You can change their order.
- Keep tab labels and buttons short. Mention the screen in your pull request if a
  phrase is ambiguous. The same English key can appear on several screens.

Run `python3 tools/translations.py check` from the repository root, or let
the pull request check run. It checks the JSON structure, duplicate and unknown
keys, empty values, and placeholders. A fluent speaker should review the wording.
Approved translations ship in an app release and work offline.
