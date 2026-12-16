[← Back to README](../README.md)

# Translation & AI Upscaling

## Manga Translation (`holo-translate`)

- Detects speech balloons, runs on-device OCR across Japanese, Korean, Chinese, and Latin scripts, and typesets translations back into 14 languages while keeping originals switchable via **TL ON / OFF**.
- Sends text per chapter to OpenAI-compatible servers, Anthropic, or Gemini with your own key (with optional **Send text pictures** mode and reasoning-budget control), plus per-run logs under **More → Translations**.

### Samples: Local, Budget Cloud and Cloud Models

Six pages each from one Japanese, one Korean and one Chinese chapter translated into English, and from one English chapter translated into Indonesian. Each was translated three times by the app with the same settings: by a local model (Qwen3.8 Flash Next, abliterated, IQ3_S, thinking off), by a budget cloud model (GPT 6 Luna, low reasoning) and by a cloud model (Claude Sonnet 5.5). The last column is the published translation of the same chapter, done by people, for reference.

![Japanese page](../.github/readme/translate-ja.jpg)
![Korean page](../.github/readme/translate-ko.jpg)
![Chinese page](../.github/readme/translate-zh.jpg)
![English page into Indonesian](../.github/readme/translate-en-id.jpg)

- All three are readable and follow the story. On plain dialogue they are close to each other and to the published translations.
- Both cloud models kept names and odd words right where the local one guessed: "kopi luwak" (local: "Co-piracle"), "Oh, it's Touya." (local: "It's Fuyuya."), "Maybe Sera and I..." (local: "Tapun, you and me and Sera").
- GPT 6 Luna is close to Sonnet on most lines and sometimes catches the tone better: 无所谓个头啊 became ""Didn't do anything," my ass!" (published: "The hell it is."; Sonnet: "What do you mean, "no big deal"?"; local: "It was no big deal at all.").
- Where the phone misread the text, Sonnet usually left it alone, while Luna and the local model made something up. 嘿嘿嘿 read as 黑黑黑 came out as "Heh heh heh." from Sonnet, "B-b-b-boyfriend?!" from Luna and "Bl-bl-black..." from the local model.
- Luna also slipped on a few small words: 안녕 선배 ("hi, senpai") became "Bye, senpai!".
- Into Indonesian, all three wrote natural, casual Indonesian. The cloud models were closest to the published wording: for "You're being too careless!" Sonnet wrote "Kamu terlalu ceroboh!", word for word what the human translator wrote, and Luna "Kau terlalu ceroboh!".
- All three are only as good as what the phone reads, since they are sent the same words. Two columns set so close that they touch (别擅自 / 上我留级啊, "Don't go making me repeat a year!"), two-line captions set close together (どこに行っても / コーヒーの匂いがする！) now read correctly, and English comic lettering in capitals reads well. Lettering drawn into the artwork (그렇 겠죠, "Yeah, I know.") is still not picked up, and white captions on a dark background can still be misread.

<sub>Translation samples from *RE: united*, *Futari no Kyori no Hakari kata* (Korean edition) and *Wolf-chan wa Sumashitai* (Chinese edition) with their English editions, and *To Aru Myouto no Nichijou* in English with its Indonesian edition, as found on MangaDex, shown only to compare the translations. All rights belong to their owners.</sub>

## On-Device AI Upscaling & Smooth Motion

- **Manga Super-Resolution**: 4× upscaling with quantized `Real-ESRGAN-General-x4v3` and `XLSR` (via LiteRT GPU/XNNPACK and optional Snapdragon QNN NPU runtime download on Android via `NpuRuntime.kt`, and ONNX/wgpu on desktop), plus `NVIDIA RTX`, `Apple AI` (`VideoToolbox` 4× super-resolution on macOS/iOS 26+), and pre-sharpening options for downloaded chapters.
- **Video Upscalers & Smooth Motion**: Enlarge video live with `Anime4K`, `Snapdragon GSR` (Android), `AMD FSR`, `NVIDIA NIS`, `NVIDIA RTX` VSR (on NVIDIA cards that support it), `Apple MetalFX`, or `Apple AI` (on Apple silicon / macOS & iOS), and build in-between frames with NVIDIA RTX frame generation where available.

### Side-by-Side Upscaling Comparisons

Every comparison below was captured directly from real Holo Manga apps running on real hardware (`holo-desktop` on Linux + NVIDIA GeForce RTX 3080, `Holo Manga.app` on macOS + Apple M2, and `dev.mangareader.app` on Android + Snapdragon / Adreno 530), fed intentionally low-resolution inputs and zoomed 2× (nearest-neighbor) so filtering differences stay clear at standard width.

#### Manga Page Upscaling (4×)

Input: a `334×480` JPEG (Q82) page enlarged 4× to `1336×1920` inside the Webtoon viewer.

![Manga face and screentone upscaling comparison](../.github/readme/upscale-manga-face.png)
![Manga speech bubble and ink lineart upscaling comparison](../.github/readme/upscale-manga-text.png)

- **`Off`**: 4× scaling from `334×480` leaves eyelashes, hair tips, and dialogue glyphs soft and blurred.
- **`XLSR (4×)`**: Fast restoration that sharpens ink outlines and small dialogue lettering while keeping faint halftone texture, though smooth grey tones show mild diagonal texture/halftone grain.
- **`Real-ESRGAN (4×)`**: Produces the cleanest white paper background and crispest heavy ink lines while merging dense screentones into smooth, denoised grey fills.
- **`NVIDIA RTX`**: Delivers balanced sharpening and clean dialogue restoration between `XLSR` and `Real-ESRGAN`, keeping natural paper contrast and cohesive ink edges.
- **`Apple AI (4×)`**: Captured on Apple M2; removes bilinear haze cleanly and restores legible small lettering with slightly softer, thicker ink stroke edges.

#### Video / Anime Upscaling (3×)

Input: a `640×360` H.264 clip (`CRF 28`) enlarged 3× to `1920×1080` in the built-in video player.

![Anime character face upscaling comparison](../.github/readme/upscale-video-character.png)
![Anime armor, beard, and ground detail upscaling comparison](../.github/readme/upscale-video-scenery.png)

- **`Off`**: 3× upscale from `640×360` leaves lineart soft and blurs fine details such as eyes, hair strands, and beard texture.
- **`Anime4K`**: Aggressively thins and darkens cel outlines while boosting local edge contrast, making cape seams and armor contours punchy alongside light bright-side halos.
- **`Snapdragon GSR`**: Captured on Android (`SH_04H`); tightens geometric edges on helmet rims, pauldrons, and cape folds with firmer directional contrast than `Off` and `AMD FSR`.
- **`AMD FSR`**: Uses EASU/RCAS edge reconstruction to tighten contours subtly while keeping flat surfaces clean and smooth without heavy grain.
- **`NVIDIA NIS`**: Applies stronger pixel-level directional sharpening to hair and armor lines, adding crispness with minor diagonal stair-stepping along curved edges.
- **`NVIDIA RTX`**: Reconstructs clean, continuous ink lines while suppressing 360p H.264 compression blocks on hair, sand, and clothing—closest overall to the `1080p` reference.
- **`Apple MetalFX`**: Captured on Apple M2; tightens cel edges cleanly while introducing a faint fine-grid sharpening texture on smooth shaded regions.
- **`Apple AI`**: Captured on Apple M2; smooths 360p compression blockiness cleanly without sharpening grain, keeping lineart softer than `NVIDIA RTX`.

<sub>Manga comparison source: *Yaeno Haruka wa 8-nin Iru!!* Chapter 4 p. 6 (via MangaDex). Anime comparison source: *Frieren: Beyond Journey's End* TOHO animation 1080p PV (`4jC3owE69iM`), shown solely to illustrate upscaling filters; all rights belong to their respective owners.</sub>

## Related Guides

- [Features](features.md)
- [Model Conversion Tools](../tools/convert-models/README.md)
- [Translation Conversion Tools](../tools/convert-translate/README.md)
