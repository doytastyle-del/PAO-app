"""Exports OmniVoice's backbone - text and audio embeddings, the Qwen3
layers with the bidirectional mask the official generate() passes, and
the audio heads - to one ONNX graph, and checks it against PyTorch on a
real step: a ready-made voice's prompt plus a sentence, conditional and
unconditional rows batched as _generate_iterative builds them.

    python -I export_backbone.py <omnivoice dir> <preset.npz> <out dir>
"""
import sys, time
import numpy as np, torch
from omnivoice.models.omnivoice import OmniVoice

model_dir, preset, out = sys.argv[1:4]
model = OmniVoice.from_pretrained(model_dir, device_map="cpu", dtype=torch.float32)
model.eval()

class Backbone(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m
    def forward(self, input_ids, audio_mask, attention_mask):
        return self.m(input_ids=input_ids, audio_mask=audio_mask, attention_mask=attention_mask).logits

def batch_for(text, p):
    codes = torch.from_numpy(p["codes"].astype(np.int64))
    target = 75
    inp = model._prepare_inference_inputs(text, target, str(p["text"]), codes, "mn", None, True)
    c_len = inp["input_ids"].shape[2]
    ids = torch.full((2, 8, c_len), 1024, dtype=torch.long)
    am = torch.zeros((2, c_len), dtype=torch.bool)
    att = torch.zeros((2, 1, c_len, c_len), dtype=torch.bool)
    ids[0] = inp["input_ids"][0]; am[0] = inp["audio_mask"][0]; att[0, :, :, :] = True
    ids[1, :, :target] = inp["input_ids"][0, :, -target:]; am[1, :target] = inp["audio_mask"][0, -target:]
    att[1, :, :target, :target] = True
    d = torch.arange(target, c_len); att[1, :, d, d] = True
    return ids, am, att

p = np.load(preset)
ids, am, att = batch_for("Энэ цүнх маш хөнгөн, бат бөх.", p)
print("step input:", tuple(ids.shape), flush=True)
wrapped = Backbone(model).eval()
with torch.no_grad():
    t = time.time(); ref = wrapped(ids, am, att).numpy(); print(f"torch cpu step {time.time()-t:.2f}s", flush=True)

onnx_path = f"{out}/omnivoice.onnx"
with torch.no_grad():
    torch.onnx.export(
        wrapped, (ids, am, att), onnx_path, dynamo=False, opset_version=17,
        input_names=["input_ids", "audio_mask", "attention_mask"], output_names=["logits"],
        dynamic_axes={"input_ids": {0: "batch", 2: "seq"}, "audio_mask": {0: "batch", 1: "seq"},
                      "attention_mask": {0: "batch", 2: "seq", 3: "seq"}, "logits": {0: "batch", 2: "seq"}},
    )
print("exported", flush=True)
np.savez(f"{out}/check.npz", input_ids=ids.numpy(), audio_mask=am.numpy(), attention_mask=att.numpy(), logits=ref)

import onnxruntime as ort
sess = ort.InferenceSession(onnx_path, providers=["CPUExecutionProvider"])
feed = {"input_ids": ids.numpy(), "audio_mask": am.numpy(), "attention_mask": att.numpy()}
t = time.time(); got = sess.run(["logits"], feed)[0]; print(f"ort cpu step {time.time()-t:.2f}s", flush=True)
t = time.time(); got = sess.run(["logits"], feed)[0]; print(f"ort cpu step (warm) {time.time()-t:.2f}s", flush=True)
print("max |diff|", float(np.abs(got - ref).max()), "argmax agree", float((got.argmax(-1) == ref.argmax(-1)).mean()))
