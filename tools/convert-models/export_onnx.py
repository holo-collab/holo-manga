"""Export the two page-sharpening models to ONNX for the desktop app, which runs them in
float on the processor through ONNX Runtime. Input and output are NCHW RGB in 0..1, any
height and width (the output is four times larger).

    python3 export_onnx.py --weights weights --out out
"""
import argparse
import os

import torch

import models

FILES = {
    "realesrgan": ("realesr-general-x4v3.pth", "real_esrgan_general_x4v3.onnx"),
    "xlsr": ("xlsr_4x_checkpoint_float32.pth.tar", "xlsr.onnx"),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--weights", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    for name, (wfile, ofile) in FILES.items():
        m = models.load_float_model(name, os.path.join(a.weights, wfile))
        x = torch.rand(1, 3, 128, 128)
        path = os.path.join(a.out, ofile)
        torch.onnx.export(m, x, path, input_names=["x"], output_names=["y"], opset_version=17,
                          dynamic_axes={"x": {2: "h", 3: "w"}, "y": {2: "h4", 3: "w4"}}, dynamo=False)
        print(f"wrote {path} ({os.path.getsize(path)} bytes)")


if __name__ == "__main__":
    main()
