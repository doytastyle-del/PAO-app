"""OmniVoice read through ONNX alone, step for step as the official
generate() does with a voice prompt: the reference that the Rust port in
PAO is written against.

    python -I read_onnx.py <backbone.onnx> <decoder.onnx> <tokenizer.json> <preset.npz> <out prefix> <lang> <sentence>...
"""
import math, re, sys, time, unicodedata, bisect
import numpy as np, onnxruntime as ort, soundfile as sf
from tokenizers import Tokenizer

backbone, decoder, tok_path, preset, out, lang = sys.argv[1:7]
sentences = sys.argv[7:]
C, V, MASK = 8, 1025, 1024
import os
STEPS, GUIDANCE, T_SHIFT, LAYER_PENALTY, POS_TEMP = int(os.environ.get('STEPS', 16)), 2.0, 0.1, 5.0, 5.0
SEPARATE = os.environ.get('SEPARATE', '1') == '1'
RATE, HOP = 24000, 960

tok = Tokenizer.from_file(tok_path)
opts = ort.SessionOptions()
net = ort.InferenceSession(backbone, opts, providers=["CPUExecutionProvider"])
dec = ort.InferenceSession(decoder, opts, providers=["CPUExecutionProvider"])
p = np.load(preset)
ref_codes, ref_text, ref_rms = p["codes"].astype(np.int64), str(p["text"]), float(p["rms"])

# --- duration (utils/duration.py, RuleDurationEstimator) ---
def weight(ch):
    code = ord(ch)
    if 65 <= code <= 90 or 97 <= code <= 122: return 1.0
    if code == 32: return 0.2
    cat = unicodedata.category(ch)
    if cat.startswith("M"): return 0.0
    if cat.startswith("P") or cat.startswith("S"): return 0.5
    if cat.startswith("Z"): return 0.2
    if cat.startswith("N"): return 3.5
    return 1.0
def target_tokens(text):
    ref_w = sum(weight(c) for c in ref_text)
    est = sum(weight(c) for c in text) / (ref_w / ref_codes.shape[1])
    if est < 50: est = 50 * (est / 50) ** (1 / 3)
    return max(1, int(est))

def combine(text):
    t = ref_text.strip() + " " + text.strip()
    t = re.sub(r"[\r\n]+", "", t)
    return re.sub(r"[ \t]+", " ", t)

def time_steps():
    t = np.linspace(0, 1, STEPS + 1)
    return T_SHIFT * t / (1 + (T_SHIFT - 1) * t)

def log_softmax(x):
    m = x.max(-1, keepdims=True)
    return x - m - np.log(np.exp(x - m).sum(-1, keepdims=True))

def generate(text, rng):
    style = tok.encode(f"<|denoise|><|lang_start|>{lang}<|lang_end|><|instruct_start|>None<|instruct_end|>").ids
    words = tok.encode(f"<|text_start|>{combine(text)}<|text_end|>", add_special_tokens=False).ids
    T = target_tokens(text)
    R = ref_codes.shape[1]
    c_len = len(style) + len(words) + R + T
    ids = np.full((2, C, c_len), MASK, dtype=np.int64)
    ids[0, :, :len(style)] = style
    ids[0, :, len(style):len(style) + len(words)] = words
    ids[0, :, len(style) + len(words):len(style) + len(words) + R] = ref_codes
    am = np.zeros((2, c_len), dtype=bool)
    am[0, c_len - T - R:] = True
    am[1, :T] = True
    att = np.zeros((2, 1, c_len, c_len), dtype=bool)
    att[0] = True
    att[1, :, :T, :T] = True
    d = np.arange(T, c_len); att[1, 0, d, d] = True
    tokens = np.full((C, T), MASK, dtype=np.int64)
    ts = time_steps(); total = T * C; rem = total; sched = []
    for s in range(STEPS):
        n = rem if s == STEPS - 1 else min(math.ceil(total * (ts[s + 1] - ts[s])), rem)
        sched.append(int(n)); rem -= int(n)
    layer = np.arange(C)[:, None].astype(np.float32)
    for s in range(STEPS):
        k = sched[s]
        if k <= 0: continue
        if SEPARATE:
            lc = net.run(["logits"], {"input_ids": ids[:1], "audio_mask": am[:1], "attention_mask": att[:1]})[0]
            lu = net.run(["logits"], {"input_ids": ids[1:, :, :T], "audio_mask": am[1:, :T], "attention_mask": att[1:, :, :T, :T]})[0]
            c = log_softmax(lc[0, :, c_len - T:, :].astype(np.float32))
            u = log_softmax(lu[0, :, :T, :].astype(np.float32))
        else:
            logits = net.run(["logits"], {"input_ids": ids, "audio_mask": am, "attention_mask": att})[0]
            c = log_softmax(logits[0, :, c_len - T:, :].astype(np.float32))
            u = log_softmax(logits[1, :, :T, :].astype(np.float32))
        lp = log_softmax(c + GUIDANCE * (c - u))
        lp[..., MASK] = -np.inf
        pred = lp.argmax(-1)
        score = lp.max(-1) - layer * LAYER_PENALTY
        g = rng.random(score.shape)
        score = score / POS_TEMP + (-np.log(-np.log(g + 1e-10) + 1e-10))
        score[tokens != MASK] = -np.inf
        flat = np.argsort(-score.ravel(), kind="stable")[:k]
        tf = tokens.ravel(); tf[flat] = pred.ravel()[flat]; tokens = tf.reshape(C, T)
        ids[0, :, c_len - T:] = tokens
        ids[1, :, :T] = tokens
    return tokens

def silence_trim(audio, mid_ms=500, edge_ms=100, thresh_db=-50, step_ms=10):
    # pydub-like: dBFS of 10 ms windows; cut silences longer than mid_ms down to mid_ms (keeping
    # mid_ms of silence around speech), and keep edge_ms of leading and trailing silence.
    win = int(RATE * step_ms / 1000)
    n = len(audio) // win
    if n == 0: return audio
    frames = audio[: n * win].reshape(n, win)
    db = 20 * np.log10(np.sqrt((frames ** 2).mean(1)) + 1e-12)
    loud = db > thresh_db
    if not loud.any(): return audio[:0]
    first, last = np.argmax(loud), n - 1 - np.argmax(loud[::-1])
    keep = np.zeros(n, bool)
    keep[max(0, first - edge_ms // step_ms): min(n, last + 1 + edge_ms // step_ms)] = True
    run = 0; limit = mid_ms // step_ms
    for i in range(first, last + 1):
        run = run + 1 if not loud[i] else 0
        if run > limit: keep[i] = False
    return frames[keep].ravel()

def finish(audio):
    audio = silence_trim(audio)
    if ref_rms < 0.1: audio = audio * ref_rms / 0.1
    k = min(int(0.1 * RATE), len(audio) // 2)
    if k > 0:
        audio[:k] *= np.linspace(0, 1, k, dtype=np.float32); audio[-k:] *= np.linspace(1, 0, k, dtype=np.float32)
    pad = np.zeros(int(0.1 * RATE), np.float32)
    return np.concatenate([pad, audio.astype(np.float32), pad])

rng = np.random.default_rng(0)
for j, text in enumerate(sentences):
    t = time.time()
    codes = generate(text, rng)
    audio = dec.run(["audio"], {"codes": codes[None]})[0][0, 0]
    audio = finish(audio)
    sf.write(f"{out}-{j}.wav", audio, RATE)
    print(f"{j}: {codes.shape[1]} frames, {len(audio)/RATE:.1f}s in {time.time()-t:.1f}s", flush=True)
