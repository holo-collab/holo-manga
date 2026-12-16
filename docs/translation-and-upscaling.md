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

- **Manga Super-Resolution**: Quantized `Real-ESRGAN-General-x4v3` and `XLSR` via LiteRT GPU/XNNPACK (plus optional Snapdragon QNN NPU runtime download on Android via `NpuRuntime.kt`), pre-sharpening options for downloaded chapters, and NVIDIA RTX VSR / Apple MetalFX support where available.
- **Desktop Video Upscalers & Smooth Motion**: Enlarge manga pages with `XLSR` or `Real-ESRGAN`, sharpen video with `Anime4K`, `AMD FSR`, `NVIDIA NIS`, `NVIDIA RTX VSR` (on NVIDIA cards that support it), or `Apple MetalFX` (on a Mac), and build in-between frames with NVIDIA RTX frame generation where available.

## Related Guides

- [Features](features.md)
- [Model Conversion Tools](../tools/convert-models/README.md)
- [Translation Conversion Tools](../tools/convert-translate/README.md)
