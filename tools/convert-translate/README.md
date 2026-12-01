# Converting the translation models

The translation pack the app downloads holds five TensorFlow Lite files and three
character lists. They are converted here from the original releases.

| File | Source | Licence |
|---|---|---|
| `sorter.tflite` | [ogkalu/comic-text-and-bubble-detector](https://huggingface.co/ogkalu/comic-text-and-bubble-detector), the float v4-s model from repo commit `5084e7d` | Apache-2.0 |
| `tracer.tflite` | [TareHimself/comic-text-mask](https://huggingface.co/TareHimself/comic-text-mask) `model.safetensors`, exported with `export_tracer.py` | MIT |
| `reader-ja.tflite` | [fumetodev/PP-OCRv6_small_rec_manga](https://huggingface.co/fumetodev/PP-OCRv6_small_rec_manga) | Apache-2.0 |
| `reader-zh.tflite` | [PaddlePaddle/PP-OCRv6_small_rec_onnx](https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx) | Apache-2.0 |
| `reader-ko.tflite` | [PaddlePaddle/korean_PP-OCRv5_mobile_rec](https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec) | Apache-2.0 |
| `ja.dict.txt`, `zh.dict.txt`, `ko.dict.txt` | `PostProcess.character_dict` from each reader's `inference.yml`, one character per line (the Japanese reader uses PP-OCRv6 small's list) | Apache-2.0 |

Put the ONNX files in one folder as `v4s_float_0514.onnx`, `ctm384.onnx`,
`ja_manga.onnx`, `v6small.onnx` and `ko.onnx`, with the three `.dict.txt` files, then:

    ONNXSIM=/path/to/onnxsim VENV=/path/to/venv ./convert.sh <onnx folder> <output folder>

`VENV` needs onnx2tf (with TensorFlow) and onnx. `ONNXSIM` must be onnxsim 0.8 or newer:
0.6 rewrites the sorter's matrix steps into a form that older TensorFlow Lite, as phones
run it, gets wrong.

Each model is simplified to fixed input sizes, converted with onnx2tf keeping the
inputs channels-first, and pinned with `pin.py` so no size is left open. The script
writes `SHA256SUMS`; the app checks every download against those sums.

`crates/translate/tests/tflite_matches_onnx.rs` checks the converted files against the
ONNX originals (set `MANGATL_TFLITE_LIB` to a desktop TensorFlow Lite C library and
`HOLO_TL_PACK` to the output folder).
