"""Float reference models (PyTorch) and the matching TensorFlow graphs used for conversion.

Both models are re-declared here from their public definitions:
  * SRVGGNetCompact  -> xinntao/Real-ESRGAN, realesrgan/archs/srvgg_arch.py (BSD-3-Clause)
  * XLSRRelease      -> quic/aimet-model-zoo, aimet_zoo_torch/common/super_resolution/models.py (BSD-3-Clause)
"""
import collections
import pickle
import types

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F


# ---------------------------------------------------------------- safe checkpoint loading
class _Stub:
    def __init__(self, *a, **k):
        pass

    def __setstate__(self, s):
        pass


_OK = {("collections", "OrderedDict"): collections.OrderedDict,
       ("collections", "defaultdict"): collections.defaultdict,
       ("builtins", "dict"): dict}


class _Unpickler(pickle.Unpickler):
    """Only tensor-rebuild globals are resolved; anything else (optimizer classes
    stored in the XLSR checkpoint) becomes an inert stub, so no code from the file runs."""

    def find_class(self, module, name):
        if (module, name) in _OK:
            return _OK[(module, name)]
        if module.startswith("torch") and ("_rebuild" in name or name.endswith("Storage")
                                           or name in ("Size", "device", "dtype")):
            return super().find_class(module, name)
        return _Stub


_pickle_mod = types.SimpleNamespace(Unpickler=_Unpickler, load=pickle.load, dump=pickle.dump,
                                    __name__="safepickle", HIGHEST_PROTOCOL=pickle.HIGHEST_PROTOCOL,
                                    DEFAULT_PROTOCOL=pickle.DEFAULT_PROTOCOL,
                                    UnpicklingError=pickle.UnpicklingError)


def load_checkpoint(path):
    c = torch.load(path, map_location="cpu", weights_only=False, pickle_module=_pickle_mod)
    return c.get("state_dict") or c.get("params") or c


# ---------------------------------------------------------------- PyTorch float models
class SRVGGNetCompact(nn.Module):
    def __init__(self, num_in_ch=3, num_out_ch=3, num_feat=64, num_conv=32, upscale=4):
        super().__init__()
        self.upscale = upscale
        body = [nn.Conv2d(num_in_ch, num_feat, 3, 1, 1), nn.PReLU(num_parameters=num_feat)]
        for _ in range(num_conv):
            body += [nn.Conv2d(num_feat, num_feat, 3, 1, 1), nn.PReLU(num_parameters=num_feat)]
        body.append(nn.Conv2d(num_feat, num_out_ch * upscale * upscale, 3, 1, 1))
        self.body = nn.ModuleList(body)
        self.upsampler = nn.PixelShuffle(upscale)

    def forward(self, x):
        out = x
        for layer in self.body:
            out = layer(out)
        out = self.upsampler(out)
        return out + F.interpolate(x, scale_factor=self.upscale, mode="nearest")


class GBlock(nn.Module):
    def __init__(self, c):
        super().__init__()
        self.net = nn.Sequential(nn.Conv2d(c, c, 3, padding=1, groups=4), nn.ReLU(),
                                 nn.Conv2d(c, c, 1))

    def forward(self, x):
        return self.net(x)


class XLSR(nn.Module):
    def __init__(self, scale=4):
        super().__init__()
        self.residual = nn.Conv2d(3, 16, 3, padding=1)
        self.cnn = nn.Sequential(nn.Conv2d(3, 32, 3, padding=1), nn.ReLU(), nn.Conv2d(32, 32, 1),
                                 GBlock(32), GBlock(32), GBlock(32))
        self.tail = nn.Sequential(nn.Conv2d(48, 32, 1), nn.ReLU(),
                                  nn.Conv2d(32, 3 * scale * scale, 3, padding=1))
        self.depth_to_space = nn.PixelShuffle(scale)
        self.clip = nn.Hardtanh(0, 1)

    def forward(self, x):
        r = self.residual(x)
        g = self.cnn(x)
        o = self.tail(torch.cat([g, r], dim=1))
        return self.clip(self.depth_to_space(o))


def load_float_model(name, sd_path):
    sd = load_checkpoint(sd_path)
    m = SRVGGNetCompact() if name == "realesrgan" else XLSR()
    m.load_state_dict(sd)
    return m.eval()


TILE = 128


# ---------------------------------------------------------------- TensorFlow graphs
def _tf():
    import tensorflow as tf
    return tf


def _w(sd, k):
    return sd[k].numpy().astype(np.float32)


def _conv_w(w):                      # torch OIHW -> TF HWIO
    return np.transpose(w, (2, 3, 1, 0))


def _d2s_perm(c_out, r):
    """TF depth_to_space reads channel (i*r+j)*C+c, PyTorch PixelShuffle reads c*r*r+i*r+j.
    Return the source channel (PyTorch order) for every TF channel slot."""
    perm = np.zeros(c_out * r * r, dtype=np.int64)
    for i in range(r):
        for j in range(r):
            for c in range(c_out):
                perm[(i * r + j) * c_out + c] = c * r * r + i * r + j
    return perm


def build_tf_function(name, sd):
    """Return a tf.function taking float32 [1,128,128,3] in 0..1 and giving [1,512,512,3]."""
    tf = _tf()

    def conv(x, w, b, groups=1):
        y = tf.nn.conv2d(x, tf.constant(_conv_w(w)), strides=1, padding="SAME")
        return tf.nn.bias_add(y, tf.constant(b))

    if name == "realesrgan":
        n = 34
        convs = [(_w(sd, f"body.{2*i}.weight"), _w(sd, f"body.{2*i}.bias")) for i in range(n)]
        alphas = [_w(sd, f"body.{2*i+1}.weight") for i in range(n - 1)]
        wl, bl = convs[-1]
        perm = _d2s_perm(3, 4)
        convs[-1] = (wl[perm], bl[perm])

        import keras
        prelus = []
        for a in alphas:
            layer = keras.layers.PReLU(shared_axes=[1, 2])      # the converter turns this into one PRELU op
            layer.build((1, TILE, TILE, a.shape[0]))
            layer.set_weights([a.reshape(1, 1, -1)])
            prelus.append(layer)

        @tf.function(input_signature=[tf.TensorSpec([1, 128, 128, 3], tf.float32)])
        def fn(x):
            y = x
            for i in range(n - 1):
                y = prelus[i](conv(y, *convs[i]))
            y = conv(y, *convs[-1])
            y = tf.nn.depth_to_space(y, 4)
            up = tf.image.resize(x, [512, 512], method="nearest")
            return y + up
        return fn

    # XLSR
    g = lambda k: _w(sd, k)
    wl, bl = g("tail.2.weight"), g("tail.2.bias")
    perm = _d2s_perm(3, 4)
    wl, bl = wl[perm], bl[perm]

    def gconv(x, w, b):
        # grouped 3x3 conv (4 groups); TF HWIO filter has in/groups input channels
        y = tf.nn.conv2d(x, tf.constant(_conv_w(w)), strides=1, padding="SAME")
        return tf.nn.bias_add(y, tf.constant(b))

    @tf.function(input_signature=[tf.TensorSpec([1, 128, 128, 3], tf.float32)])
    def fn(x):
        r = conv(x, g("residual.weight"), g("residual.bias"))
        y = tf.nn.relu(conv(x, g("cnn.0.weight"), g("cnn.0.bias")))
        y = conv(y, g("cnn.2.weight"), g("cnn.2.bias"))
        for k in (3, 4, 5):
            y = tf.nn.relu(gconv(y, g(f"cnn.{k}.net.0.weight"), g(f"cnn.{k}.net.0.bias")))
            y = conv(y, g(f"cnn.{k}.net.2.weight"), g(f"cnn.{k}.net.2.bias"))
        y = tf.concat([y, r], axis=-1)
        y = tf.nn.relu(conv(y, g("tail.0.weight"), g("tail.0.bias")))
        y = conv(y, wl, bl)
        y = tf.nn.depth_to_space(y, 4)
        return tf.clip_by_value(y, 0.0, 1.0)
    return fn
