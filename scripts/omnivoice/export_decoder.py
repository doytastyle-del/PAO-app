"""Exports OmniVoice's audio decoder (the Higgs Audio v2 tokenizer's
decode: codes (1, 8, T) -> 24 kHz audio) to ONNX and checks it against
PyTorch on a ready-made voice's codes.

    python -I export_decoder.py <omnivoice dir> <preset.npz> <out dir>
"""
import sys, time
import numpy as np, torch
from omnivoice.models.omnivoice import OmniVoice

model_dir, preset, out = sys.argv[1:4]
model = OmniVoice.from_pretrained(model_dir, device_map="cpu", dtype=torch.float32)
tok = model.audio_tokenizer.eval()
print(type(tok).__name__, "hop", tok.config.hop_length, "rate", tok.config.frame_rate, flush=True)

class Decoder(torch.nn.Module):
    def __init__(self, t):
        super().__init__()
        self.t = t
    def forward(self, codes):
        return self.t.decode(codes).audio_values

codes = torch.from_numpy(np.load(preset)["codes"].astype(np.int64)).unsqueeze(0)
dec = Decoder(tok).eval()
with torch.no_grad():
    ref = dec(codes).numpy()
print("torch audio", ref.shape, flush=True)
path = f"{out}/decoder.onnx"
with torch.no_grad():
    torch.onnx.export(dec, (codes,), path, dynamo=False, opset_version=17, input_names=["codes"],
                      output_names=["audio"], dynamic_axes={"codes": {2: "frames"}, "audio": {2: "samples"}})
import onnxruntime as ort
s = ort.InferenceSession(path, providers=["CPUExecutionProvider"])
got = s.run(["audio"], {"codes": codes.numpy()})[0]
print("onnx audio", got.shape, "max |diff|", float(np.abs(got - ref).max()), flush=True)
longer = torch.cat([codes, codes, codes], dim=2)
with torch.no_grad():
    r2 = dec(longer).numpy()
g2 = s.run(["audio"], {"codes": longer.numpy()})[0]
print("3x length:", g2.shape, "max |diff|", float(np.abs(g2 - r2).max()))
