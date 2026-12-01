#!/usr/bin/env python3
"""Convert the two page-sharpening models to 8-bit TensorFlow Lite files.

Sources (both BSD-3-Clause):
  Real-ESRGAN General x4v3  https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth
  XLSR 4x float checkpoint  https://github.com/quic/aimet-model-zoo/releases/download/phase_2_february_artifacts/xlsr_4x_checkpoint_float32.pth.tar
  (XLSR layout: aimet_zoo_torch/common/super_resolution/models.py in https://github.com/quic/aimet-model-zoo)

Steps (see README.md next to this file):
  python3 -m venv venv && . venv/bin/activate
  pip install torch --index-url https://download.pytorch.org/whl/cpu
  pip install tensorflow ai-edge-litert pillow numpy
  python3 convert.py --weights DIR_WITH_THE_TWO_DOWNLOADS --calib DIR_OF_PAGE_IMAGES --out OUT_DIR

The script rebuilds each network as a TensorFlow graph from the original weights, checks
that it matches the PyTorch model, then runs TensorFlow Lite's full-integer post-training
quantization (int8 weights per channel, int8 activations, uint8 model input and output).
Only open-source tools are involved; no vendor service is used.
"""
import argparse
import glob
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models  # noqa: E402

TILE = 128
FILES = {
    "realesrgan": ("realesr-general-x4v3.pth", "real_esrgan_general_x4v3_w8a8.tflite"),
    "xlsr": ("xlsr_4x_checkpoint_float32.pth.tar", "xlsr_w8a8.tflite"),
}


def load_pages(calib_dir):
    """Return a list of float32 HxWx3 images in 0..1 from .png/.jpg/.webp or raw 836x1200 .rgba."""
    from PIL import Image
    pages = []
    for p in sorted(glob.glob(os.path.join(calib_dir, "*"))):
        if p.endswith(".rgba"):
            a = np.fromfile(p, np.uint8).reshape(1200, 836, 4)[..., :3]
        elif p.lower().endswith((".png", ".jpg", ".jpeg", ".webp")):
            a = np.asarray(Image.open(p).convert("RGB"))
        else:
            continue
        pages.append(a.astype(np.float32) / 255.0)
    return pages


def synthetic_tiles(rng, n=24):
    """Line-art style tiles: ink strokes and screentone dots on white, plus black/white anchors."""
    from PIL import Image, ImageDraw
    out = [np.zeros((TILE, TILE, 3), np.float32), np.ones((TILE, TILE, 3), np.float32)]
    for _ in range(n):
        im = Image.new("L", (TILE, TILE), 255)
        d = ImageDraw.Draw(im)
        for _ in range(int(rng.integers(3, 12))):
            pts = [tuple(rng.integers(0, TILE, 2)) for _ in range(2)]
            d.line(pts, fill=int(rng.integers(0, 80)), width=int(rng.integers(1, 4)))
        if rng.random() < 0.5:
            step = int(rng.integers(3, 7))
            for y in range(0, TILE, step):
                for x in range(0, TILE, step):
                    d.ellipse([x, y, x + 1, y + 1], fill=int(rng.integers(90, 170)))
        a = np.asarray(im, np.float32) / 255.0
        out.append(np.repeat(a[..., None], 3, axis=2))
    return out


def calibration_tiles(pages, count=200, seed=0):
    rng = np.random.default_rng(seed)
    tiles = synthetic_tiles(rng)
    while len(tiles) < count and pages:
        p = pages[int(rng.integers(len(pages)))]
        y = int(rng.integers(0, p.shape[0] - TILE))
        x = int(rng.integers(0, p.shape[1] - TILE))
        tiles.append(p[y:y + TILE, x:x + TILE])
    return tiles


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--weights", required=True)
    ap.add_argument("--calib", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", choices=list(FILES))
    ap.add_argument("--count", type=int, default=200)
    a = ap.parse_args()
    import tensorflow as tf
    import torch

    os.makedirs(a.out, exist_ok=True)
    pages = load_pages(a.calib)
    tiles = calibration_tiles(pages, a.count)
    print(f"{len(pages)} calibration pages, {len(tiles)} tiles")
    for name, (wfile, ofile) in FILES.items():
        if a.only and a.only != name:
            continue
        wpath = os.path.join(a.weights, wfile)
        sd = models.load_checkpoint(wpath)
        fn = models.build_tf_function(name, sd)
        ref = models.load_float_model(name, wpath)
        x = tiles[len(tiles) // 2][None]
        with torch.no_grad():
            want = ref(torch.from_numpy(x).permute(0, 3, 1, 2)).permute(0, 2, 3, 1).numpy()
        got = fn(tf.constant(x)).numpy()
        err = float(np.abs(want - got).max())
        print(f"{name}: TF graph vs PyTorch max abs diff {err:.2e}")
        assert err < 1e-3, "TF graph does not match the PyTorch model"

        conv = tf.lite.TFLiteConverter.from_concrete_functions([fn.get_concrete_function()], None)
        conv.optimizations = [tf.lite.Optimize.DEFAULT]
        conv.representative_dataset = lambda: ([t[None].astype(np.float32)] for t in tiles)
        conv.target_spec.supported_ops = [tf.lite.OpsSet.TFLITE_BUILTINS_INT8]
        conv.inference_input_type = tf.uint8
        conv.inference_output_type = tf.uint8
        data = conv.convert()
        path = os.path.join(a.out, ofile)
        open(path, "wb").write(data)
        print(f"wrote {path} ({len(data)} bytes)")


if __name__ == "__main__":
    main()
