# Converting the page-sharpening models

The app embeds two 8-bit TensorFlow Lite files. They are converted here from the original
BSD-3-Clause releases with open-source tools (PyTorch, TensorFlow Lite converter).

Sources:
- Real-ESRGAN General x4v3: https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth
- XLSR 4x (float checkpoint): https://github.com/quic/aimet-model-zoo/releases/download/phase_2_february_artifacts/xlsr_4x_checkpoint_float32.pth.tar
  (network layout from `aimet_zoo_torch/common/super_resolution/models.py` in https://github.com/quic/aimet-model-zoo)

Steps:

    python3 -m venv venv && . venv/bin/activate
    pip install torch --index-url https://download.pytorch.org/whl/cpu
    pip install tensorflow ai-edge-litert pillow numpy
    # download the two weight files above into ./weights, put a few manga pages in ./calib
    CUDA_VISIBLE_DEVICES=-1 python3 convert.py --weights weights --calib calib --out out
    python3 evaluate.py --weights weights --pages calib --old OLD.tflite --new out/xlsr_w8a8.tflite --model xlsr

`calib` takes .png/.jpg/.webp pages, or raw 836x1200 RGBA dumps. The weight files are not stored in git.
