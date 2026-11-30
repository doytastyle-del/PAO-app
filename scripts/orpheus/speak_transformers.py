"""Reads Mongolian with Dorjzodovsuren/MongolianTTS_elevenlabs_v6 (Orpheus
3B) the way its demo (Spaces app.py) does: the text lowered, numbers in
words, split at . ! ?, each piece prompted as "Bataa: <text>" between
SOH and EOT/EOH, sampled with the demo's defaults, the audio tokens
regrouped into SNAC's three layers and decoded at 24 kHz, 0.2 s between.

    python -I speak_transformers.py <model dir> <snac dir> <out.wav> <text>
"""
import re, sys, time
import numpy as np, soundfile as sf, torch
from snac import SNAC
from transformers import AutoModelForCausalLM, AutoTokenizer

model_dir, snac_dir, out, text = sys.argv[1:5]
dev = "mps" if torch.backends.mps.is_available() else "cpu"
t0 = time.time()
snac = SNAC.from_pretrained(snac_dir).eval().to(dev)
model = AutoModelForCausalLM.from_pretrained(model_dir, dtype=torch.float16).to(dev).eval()
tok = AutoTokenizer.from_pretrained(model_dir)
print(f"loaded in {time.time()-t0:.1f}s on {dev}", flush=True)

units = ["", "нэг", "хоёр", "гурав", "дөрөв", "тав", "зургаа", "долоо", "найм", "ес"]
tens = ["", "арван", "хорин", "гучин", "дөчин", "тавин", "жаран", "далан", "наян", "ерөн"]
hundreds = ["", "нэг зуун", "хоёр зуун", "гурав зуун", "дөрөв зуун", "тав зуун", "зургаа зуун", "долоо зуун", "найм зуун", "ес зуун"]
def words(n):
    if n == 0: return "тэг"
    parts = []
    if n >= 1000: parts.append(units[n // 1000] + " мянган"); n %= 1000
    if n >= 100: parts.append(hundreds[n // 100]); n %= 100
    if n >= 10: parts.append(tens[n // 10]); n %= 10
    if n > 0: parts.append(units[n])
    return " ".join(parts)
def prep(t):
    t = t.lower().replace("-", " ")
    t = re.sub(r"\d+", lambda m: words(int(m.group())), t)
    return re.sub(r"\s+", " ", t).strip()

segments, cur = [], ""
for part in re.split(r"([.!?]+)", text):
    if re.match(r"[.!?]+", part):
        cur += part; segments.append(cur.strip()); cur = ""
    else:
        cur += part
if cur.strip(): segments.append(cur.strip())

audio, total_tokens, t1 = [], 0, time.time()
for seg in [s for s in segments if s]:
    ids = tok(f"Bataa: {prep(seg)}", return_tensors="pt").input_ids
    ids = torch.cat([torch.tensor([[128259]]), ids, torch.tensor([[128009, 128260]])], dim=1).to(dev)
    t = time.time()
    with torch.no_grad():
        gen = model.generate(input_ids=ids, attention_mask=torch.ones_like(ids), max_new_tokens=2500,
                             do_sample=True, temperature=0.05, top_p=1.0, top_k=50, repetition_penalty=3.5,
                             no_repeat_ngram_size=10, eos_token_id=128258, pad_token_id=128258, use_cache=True)
    gen = gen.cpu()
    starts = (gen == 128257).nonzero(as_tuple=True)[1]
    raw = gen[:, starts[-1].item() + 1:] if len(starts) else gen
    raw = raw.squeeze(); raw = raw[raw != 128258]
    raw = raw[: (raw.size(0) // 7) * 7]
    codes = (raw - 128266).tolist()
    total_tokens += len(codes)
    l1, l2, l3 = [], [], []
    for i in range(len(codes) // 7):
        c = codes[7 * i: 7 * i + 7]
        l1.append(c[0]); l2 += [c[1] - 4096, c[4] - 4 * 4096]; l3 += [c[2] - 2 * 4096, c[3] - 3 * 4096, c[5] - 5 * 4096, c[6] - 6 * 4096]
    if not l1:
        print("no audio for:", seg); continue
    if min(l1 + l2 + l3) < 0 or max(l1 + l2 + l3) > 4095:
        print("codes out of range for:", seg); continue
    with torch.inference_mode():
        wav = snac.decode([torch.tensor(x, device=dev).unsqueeze(0) for x in (l1, l2, l3)]).squeeze().float().cpu().numpy()
    audio += [wav, np.zeros(int(24000 * 0.2), np.float32)]
    print(f"  {len(codes)} tokens, {len(wav)/24000:.1f}s in {time.time()-t:.1f}s ({len(codes)/(time.time()-t):.0f} tok/s)", flush=True)
sound = np.concatenate(audio) if audio else np.zeros(1, np.float32)
sf.write(out, sound, 24000)
print(f"total {len(sound)/24000:.1f}s of audio in {time.time()-t1:.1f}s, {total_tokens} tokens", flush=True)
