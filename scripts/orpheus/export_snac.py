"""Exports SNAC 24 kHz's decoder (codes of its three layers to audio) to
ONNX, and checks it against PyTorch with the noise blocks silenced on
both sides (the shipped graph keeps them).

    python -I export_snac.py <snac dir> <out dir>
"""
import sys
import numpy as np, torch, onnxruntime as ort
from snac import SNAC
import snac.layers as layers

snac_dir, out = sys.argv[1:3]
model = SNAC.from_pretrained(snac_dir).eval()

class Decoder(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m
    def forward(self, c1, c2, c3):
        # from_codes, written so the export keeps every length dynamic:
        # repeat_interleave traces to a reshape of fixed size.
        z = None
        for i, c in enumerate((c1, c2, c3)):
            q = self.m.quantizer.quantizers[i]
            zq = q.out_proj(torch.nn.functional.embedding(c, q.codebook.weight).transpose(1, 2))
            if q.stride > 1:
                zq = zq.unsqueeze(-1).expand(-1, -1, -1, q.stride).flatten(2)
            z = zq if z is None else z + zq
        return self.m.decoder(z)

T = 25
codes = [torch.randint(0, 4096, (1, T * k)) for k in (1, 2, 4)]
dec = Decoder(model).eval()
path = f"{out}/snac_decoder.onnx"
with torch.no_grad():
    torch.onnx.export(dec, tuple(codes), path, dynamo=False, opset_version=17,
                      input_names=["codes_0", "codes_1", "codes_2"], output_names=["audio"],
                      dynamic_axes={"codes_0": {1: "t"}, "codes_1": {1: "t2"}, "codes_2": {1: "t4"}, "audio": {2: "n"}})
print("exported")
# Check, with the noise silenced on both sides.
orig = layers.NoiseBlock.forward
layers.NoiseBlock.forward = lambda self, x: x
with torch.no_grad():
    ref = model.decode(codes).numpy()
    mine = dec(*codes).numpy()
print("rewritten from_codes vs SNAC's own: max |diff|", float(np.abs(mine - ref).max()))
quiet = f"{out}/snac_decoder_quiet.onnx"
with torch.no_grad():
    torch.onnx.export(dec, tuple(codes), quiet, dynamo=False, opset_version=17,
                      input_names=["codes_0", "codes_1", "codes_2"], output_names=["audio"],
                      dynamic_axes={"codes_0": {1: "t"}, "codes_1": {1: "t2"}, "codes_2": {1: "t4"}, "audio": {2: "n"}})
layers.NoiseBlock.forward = orig
s = ort.InferenceSession(quiet, providers=["CPUExecutionProvider"])
got = s.run(["audio"], {f"codes_{i}": c.numpy() for i, c in enumerate(codes)})[0]
print("quiet graph vs torch: shape", got.shape, ref.shape, "max |diff|", float(np.abs(got - ref).max()))
longer = [torch.randint(0, 4096, (1, 3 * T * k)) for k in (1, 2, 4)]
layers.NoiseBlock.forward = lambda self, x: x
with torch.no_grad():
    ref3 = model.decode(longer).numpy()
layers.NoiseBlock.forward = orig
got3 = s.run(["audio"], {f"codes_{i}": c.numpy() for i, c in enumerate(longer)})[0]
print("quiet graph, 3x length vs torch: max |diff|", float(np.abs(got3 - ref3).max()))
s2 = ort.InferenceSession(path, providers=["CPUExecutionProvider"])
print("shipped graph, 3x length:", s2.run(["audio"], {f"codes_{i}": c.numpy() for i, c in enumerate(longer)})[0].shape)
