#!/bin/sh
# Convert the translation models to TensorFlow Lite for the phone, and list
# their SHA-256 sums for the app to check downloads against.
#
#   VENV=/path/to/venv ./convert.sh <folder with the ONNX models> <output folder>
#
# The venv needs onnx2tf (with TensorFlow) and onnx; ONNXSIM may point at an
# onnxsim from another venv. It must be 0.8 or newer: 0.6 turns the sorter's
# matrix steps into a form older TensorFlow Lite (as on phones) gets wrong.
# See README.md for where each model comes from.
set -e
SRC="$1"; OUT="$2"
V="${VENV:?set VENV to a venv with onnxsim and onnx2tf}/bin"
HERE=$(cd "$(dirname "$0")" && pwd)
SIM="${ONNXSIM:-$V/onnxsim}"
"$SIM" --version 2>/dev/null | grep -Eq 'v?(0\.([89]|[1-9][0-9])|[1-9][0-9]*)\.[0-9]' || { echo "onnxsim 0.8 or newer needed: $("$SIM" --version 2>&1)"; exit 1; }
mkdir -p "$OUT"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT

# one <onnx> <tflite name> <input to keep channels-first, or -> <shape>...
one() {
    in="$1"; name="$2"; keep="$3"; shift 3
    rm -rf "$W/sim.onnx" "$W/tf"
    "$SIM" "$in" "$W/sim.onnx" --overwrite-input-shape "$@" > /dev/null
    # -kat keeps the input channels-first, as the app hands it over.
    if [ "$keep" = - ]; then kat=""; else kat="-kat $keep"; fi
    "$V/onnx2tf" -i "$W/sim.onnx" -o "$W/tf" -nuo $kat > "$W/log" 2>&1 || { tail -20 "$W/log"; exit 1; }
    "$V/python" "$HERE/pin.py" "$W/tf/sim_float32.tflite" "$OUT/$name"
}

# The Korean reader is saved in an old ONNX version that the tools refuse.
"$V/python" -c "
import onnx, sys
m = onnx.load(sys.argv[1]); m.ir_version = max(m.ir_version, 8); onnx.save(m, sys.argv[2])" "$SRC/ko.onnx" "$W/ko8.onnx"

one "$SRC/v4s_float_0514.onnx" sorter.tflite images images:1,3,640,640 orig_target_sizes:1,2
one "$SRC/ctm384.onnx" tracer.tflite x x:1,3,384,384
one "$SRC/ja_manga.onnx" reader-ja.tflite x x:1,3,48,640
one "$SRC/v6small.onnx" reader-zh.tflite x x:1,3,48,640
one "$W/ko8.onnx" reader-ko.tflite x x:1,3,48,640
for l in ja zh ko; do cp "$SRC/$l.dict.txt" "$OUT/$l.dict.txt"; done

cd "$OUT"
: > SHA256SUMS
for f in sorter.tflite tracer.tflite reader-ja.tflite reader-zh.tflite reader-ko.tflite ja.dict.txt zh.dict.txt ko.dict.txt; do
    echo "$(sha256sum "$f" | cut -d' ' -f1)  $(stat -c %s "$f")  $f" >> SHA256SUMS
done
cat SHA256SUMS
