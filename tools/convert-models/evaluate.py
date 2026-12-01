#!/usr/bin/env python3
"""Compare two .tflite files against the PyTorch float model on 128x128 tiles cut from page images.

  python3 evaluate.py --weights DIR --pages DIR --old OLD.tflite --new NEW.tflite --model realesrgan|xlsr
         [--holdout 3,4] [--png side_by_side.png]
"""
import argparse, glob, os, sys
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import models  # noqa: E402
from convert import load_pages, TILE  # noqa: E402


def run_tflite(path, tiles):
    from ai_edge_litert.interpreter import Interpreter
    it = Interpreter(model_path=path)
    it.allocate_tensors()
    i, o = it.get_input_details()[0], it.get_output_details()[0]
    outs = []
    for t in tiles:
        q = np.clip(np.round(t * 255), 0, 255).astype(np.uint8)[None]      # both models take scale 1/255, zp 0
        assert abs(i["quantization"][0] - 1 / 255) < 1e-6 and i["quantization"][1] == 0
        it.set_tensor(i["index"], q)
        it.invoke()
        y = it.get_tensor(o["index"]).astype(np.float32)[0]
        s, z = o["quantization"]
        outs.append(np.clip((y - z) * s, 0, 1))                              # what the app reads after dequantising
    return outs


def psnr(a, b):
    a8, b8 = np.round(a * 255), np.round(b * 255)
    mse = np.mean((a8 - b8) ** 2)
    return 99.0 if mse == 0 else 10 * np.log10(255 ** 2 / mse)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--weights", required=True)
    ap.add_argument("--pages", required=True)
    ap.add_argument("--old", required=True)
    ap.add_argument("--new", required=True)
    ap.add_argument("--model", required=True, choices=["realesrgan", "xlsr"])
    ap.add_argument("--holdout", default="3,4", help="indexes of pages not used for calibration")
    ap.add_argument("--per-page", type=int, default=12)
    ap.add_argument("--png")
    a = ap.parse_args()
    import torch
    wfile = {"realesrgan": "realesr-general-x4v3.pth", "xlsr": "xlsr_4x_checkpoint_float32.pth.tar"}[a.model]
    ref = models.load_float_model(a.model, os.path.join(a.weights, wfile))
    pages = load_pages(a.pages)
    hold = {int(x) for x in a.holdout.split(",") if x}
    rng = np.random.default_rng(123)           # different seed from the calibration tiles
    groups = {"calibration pages": [], "held-out pages": []}
    for idx, p in enumerate(pages):
        got = 0
        while got < a.per_page:
            y, x = int(rng.integers(0, p.shape[0] - TILE)), int(rng.integers(0, p.shape[1] - TILE))
            t = p[y:y + TILE, x:x + TILE]
            if t.std() < 0.05:
                continue
            groups["held-out pages" if idx in hold else "calibration pages"].append(t)
            got += 1
    first = None
    for name, tiles in groups.items():
        if not tiles:
            continue
        with torch.no_grad():
            fl = [np.clip(ref(torch.from_numpy(t[None]).permute(0, 3, 1, 2)).permute(0, 2, 3, 1).numpy()[0], 0, 1)
                  for t in tiles]
        old, new = run_tflite(a.old, tiles), run_tflite(a.new, tiles)
        po = [psnr(o, f) for o, f in zip(old, fl)]
        pn = [psnr(n, f) for n, f in zip(new, fl)]
        print(f"{a.model:11s} {name:18s} tiles={len(tiles):3d}  old-vs-float {np.mean(po):6.2f} dB  new-vs-float {np.mean(pn):6.2f} dB  "
              f"(min old {min(po):.2f}, min new {min(pn):.2f})")
        if first is None:
            first = (tiles, fl, old, new, pn)
    if a.png:
        from PIL import Image
        tiles, fl, old, new, pn = (first if not groups["held-out pages"] else None) or (None,) * 5
        # use a held-out tile with the most detail for the picture
        src = groups["held-out pages"] or groups["calibration pages"]
        k = int(np.argmax([t.std() for t in src]))
        t = src[k]
        with torch.no_grad():
            f = np.clip(ref(torch.from_numpy(t[None]).permute(0, 3, 1, 2)).permute(0, 2, 3, 1).numpy()[0], 0, 1)
        o, n = run_tflite(a.old, [t])[0], run_tflite(a.new, [t])[0]
        up = np.repeat(np.repeat(t, 4, 0), 4, 1)
        panels = [up, f, o, n]
        crop = lambda im: im[128:384, 128:384]          # 256x256 centre, 4x output pixels
        row = np.concatenate([crop(p) for p in panels], axis=1)
        Image.fromarray((row * 255).round().astype(np.uint8)).resize((row.shape[1] * 2, row.shape[0] * 2), Image.NEAREST).save(a.png)
        print("saved", a.png, "(left to right: nearest input, float PyTorch, old AI Hub file, new converted file)")


if __name__ == "__main__":
    main()
