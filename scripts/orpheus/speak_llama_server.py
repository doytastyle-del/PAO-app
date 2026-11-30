"""Reads Mongolian with the Orpheus GGUF through a running llama-server:
the demo's prompt as token ids, its sampling (temperature 0.05, top-k 50,
repetition penalty 3.5 over the whole context), audio tokens back as ids,
decoded by SNAC at 24 kHz.

    python -I speak_llama_server.py <server url> <tokenizer dir> <snac dir> <out.wav> <text>
"""
import json, re, sys, time, urllib.request
import numpy as np, soundfile as sf, torch
from snac import SNAC
from transformers import AutoTokenizer

url, tok_dir, snac_dir, out, text = sys.argv[1:6]
tok = AutoTokenizer.from_pretrained(tok_dir)
snac = SNAC.from_pretrained(snac_dir).eval()
units = ["", "нэг", "хоёр", "гурав", "дөрөв", "тав", "зургаа", "долоо", "найм", "ес"]
tens = ["", "арван", "хорин", "гучин", "дөчин", "тавин", "жаран", "далан", "наян", "ерөн"]
hundreds = ["", "нэг зуун", "хоёр зуун", "гурав зуун", "дөрөв зуун", "тав зуун", "зургаа зуун", "долоо зуун", "найм зуун", "ес зуун"]
def words(n):
    if n == 0: return "тэг"
    p = []
    if n >= 1000: p.append(units[n // 1000] + " мянган"); n %= 1000
    if n >= 100: p.append(hundreds[n // 100]); n %= 100
    if n >= 10: p.append(tens[n // 10]); n %= 10
    if n > 0: p.append(units[n])
    return " ".join(p)
def prep(t):
    t = t.lower().replace("-", " ")
    t = re.sub(r"\d+", lambda m: words(int(m.group())), t)
    return re.sub(r"\s+", " ", t).strip()
segments, cur = [], ""
for part in re.split(r"([.!?]+)", text):
    if re.match(r"[.!?]+", part): cur += part; segments.append(cur.strip()); cur = ""
    else: cur += part
if cur.strip(): segments.append(cur.strip())

audio, t_all, n_all = [], time.time(), 0
for seg in [s for s in segments if s]:
    ids = [128259] + tok(f"Bataa: {prep(seg)}").input_ids + [128009, 128260]
    body = {"prompt": ids, "n_predict": 2500, "temperature": 0.05, "top_k": 50, "top_p": 1.0, "min_p": 0.0,
            "repeat_penalty": 3.5, "repeat_last_n": 4096, "stop": ["<custom_token_2>"], "return_tokens": True,
            "cache_prompt": False, "samplers": ["penalties", "top_k", "top_p", "temperature"]}
    t = time.time()
    req = urllib.request.Request(url + "/completion", data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    reply = json.loads(urllib.request.urlopen(req, timeout=600).read())
    toks = reply.get("tokens", [])
    if 128257 in toks: toks = toks[len(toks) - toks[::-1].index(128257):]
    toks = [x for x in toks if x != 128258]
    toks = toks[: len(toks) // 7 * 7]
    codes = [x - 128266 for x in toks]
    n_all += len(codes)
    l1, l2, l3 = [], [], []
    for i in range(len(codes) // 7):
        c = codes[7 * i: 7 * i + 7]
        l1.append(c[0]); l2 += [c[1] - 4096, c[4] - 4 * 4096]; l3 += [c[2] - 2 * 4096, c[3] - 3 * 4096, c[5] - 5 * 4096, c[6] - 6 * 4096]
    took = time.time() - t
    if not l1 or min(l1 + l2 + l3) < 0 or max(l1 + l2 + l3) > 4095:
        print("bad codes for:", seg, len(codes), reply.get("stop_type"), reply.get("stopping_word")); continue
    with torch.inference_mode():
        wav = snac.decode([torch.tensor(x).unsqueeze(0) for x in (l1, l2, l3)]).squeeze().numpy()
    audio += [wav, np.zeros(int(24000 * 0.2), np.float32)]
    print(f"  {len(codes)} tokens in {took:.1f}s ({len(codes)/took:.0f} tok/s), {len(wav)/24000:.1f}s, stop={reply.get('stop_type')}", flush=True)
sound = np.concatenate(audio)
sf.write(out, sound, 24000)
print(f"total {len(sound)/24000:.1f}s of audio in {time.time()-t_all:.1f}s", flush=True)
