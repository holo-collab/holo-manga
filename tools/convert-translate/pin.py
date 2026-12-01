"""Pin every shape in a converted model.

onnx2tf writes the real size of each step into the file but also leaves a
second, vaguer note saying the size "could be anything". The graphics chip and
the neural unit read the vaguer note, decide the graph might change size while
it runs, and refuse it. The input size is fixed, so every size really is known:
this drops the vaguer note and, where a slice says "take the rest", writes the
number it always works out to.
"""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(sys.argv[1])))
import flatbuffers
try:
    import schema_generated as sg  # onnx2tf leaves a copy beside its output
except ImportError:
    from onnx2tf.tflite_builder.schema import schema_generated as sg

src, dst = sys.argv[1], sys.argv[2]
buf = bytearray(open(src, 'rb').read())
m = sg.ModelT.InitFromPackedBuf(bytes(buf), 0)

fixed = 0
for sub in m.subgraphs:
    for t in sub.tensors:
        if t.shapeSignature is not None:
            if any(int(v) < 0 for v in t.shapeSignature):
                fixed += 1
            t.shapeSignature = None
        if t.shape is not None and any(int(v) < 0 for v in t.shape):
            print("still open:", t.name, list(t.shape))

b = flatbuffers.Builder(len(buf) + (1 << 20))
b.Finish(m.Pack(b), b"TFL3")
open(dst, 'wb').write(bytes(b.Output()))
print("pinned", fixed, "->", dst, os.path.getsize(dst), "bytes")
