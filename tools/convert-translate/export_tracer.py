"""Export TareHimself's comic-text-mask (MIT) to ONNX with its scaling and the
final sigmoid built in, so the app hands it plain 0..1 pixels and gets back
the chance that each pixel is writing.

    python export_tracer.py model.safetensors ctm384.onnx

Needs torch, segmentation-models-pytorch and safetensors.
"""
import sys
import torch
import segmentation_models_pytorch as smp
from safetensors.torch import load_file

src, dst = sys.argv[1], sys.argv[2]
m = smp.Unet(encoder_name="resnet18", encoder_weights=None, in_channels=3, classes=1,
             decoder_channels=[256, 128, 64, 32, 16], decoder_interpolation="nearest")
m.load_state_dict(load_file(src), strict=True)
m.eval()
mean = torch.tensor([0.485, 0.456, 0.406]).view(1, 3, 1, 1)
std = torch.tensor([0.229, 0.224, 0.225]).view(1, 3, 1, 1)


class Tracer(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m
        self.register_buffer("mean", mean)
        self.register_buffer("std", std)

    def forward(self, x):  # x: 1x3x384x384, 0..1
        return torch.sigmoid(self.m((x - self.mean) / self.std))


torch.onnx.export(Tracer(m), torch.rand(1, 3, 384, 384), dst, input_names=["x"], output_names=["prob"],
                  opset_version=17, dynamo=False)
print("wrote", dst)
