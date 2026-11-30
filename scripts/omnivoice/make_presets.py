"""Makes OmniVoice's ready-made Mongolian voices: for each of a male and a
female voice, designed takes of one reference sentence over a few seeds,
each heard back by the Mongolian recogniser; the clearest becomes the
voice's prompt (its audio codes, text and loudness), saved as .npz, and
then reads the test sentences through the official cloning path.

    python -I make_presets.py <omnivoice dir> <recogniser dir> <out dir> <sentences file>
"""
import re, sys, time
import numpy as np, soundfile as sf, torch, librosa
from omnivoice.models.omnivoice import OmniVoice
from transformers import Wav2Vec2ForCTC, Wav2Vec2Processor

model_dir, rec_dir, out, sentences_file = sys.argv[1:5]
sentences = [l.strip() for l in open(sentences_file) if l.strip()]
REF = "Сайн байна уу, би танд хамгийн сайн бүтээгдэхүүнийг санал болгож байна."
VOICES = {"nam": "male, young adult", "nu": "female, young adult"}
SEEDS = range(4)

proc = Wav2Vec2Processor.from_pretrained(rec_dir)
rec = Wav2Vec2ForCTC.from_pretrained(rec_dir).eval()

def norm(s):
    s = s.lower().replace("ё", "е")
    return " ".join(re.sub(r"[^\w\s]", " ", s).split())

def edits(a, b):
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]

def cer(wav, sr, text):
    w = librosa.resample(wav.astype(np.float32), orig_sr=sr, target_sr=16000)
    with torch.no_grad():
        ids = rec(proc(w, sampling_rate=16000, return_tensors="pt").input_values).logits.argmax(-1)
    heard = norm(proc.batch_decode(ids)[0])
    ref = norm(text)
    return edits(ref, heard) / len(ref), heard

model = OmniVoice.from_pretrained(model_dir, device_map="mps", dtype=torch.float16)
sr = model.sampling_rate
for name, instruct in VOICES.items():
    takes = []
    for seed in SEEDS:
        torch.manual_seed(seed)
        wav = model.generate(text=REF, language="mn", instruct=instruct)[0]
        c, heard = cer(wav, sr, REF)
        sf.write(f"{out}/{name}-take{seed}.wav", wav, sr)
        takes.append((c, seed, wav))
        print(f"{name} seed {seed}: CER {c*100:.1f}% {len(wav)/sr:.1f}s | {heard}", flush=True)
    c, seed, wav = min(takes, key=lambda t: t[0])
    prompt = model.create_voice_clone_prompt(ref_audio=(torch.from_numpy(wav), sr), ref_text=REF)
    codes = prompt.ref_audio_tokens.cpu().numpy().astype(np.int16)
    np.savez(f"{out}/{name}.npz", codes=codes, text=np.array(prompt.ref_text), rms=np.array(prompt.ref_rms, dtype=np.float32), seed=np.array(seed))
    print(f"{name}: chose seed {seed} (CER {c*100:.1f}%), prompt codes {codes.shape}, rms {prompt.ref_rms:.3f}, text {prompt.ref_text!r}", flush=True)
    for j, text in enumerate(sentences):
        torch.manual_seed(0)
        t = time.time()
        wav = model.generate(text=text, language="mn", voice_clone_prompt=prompt)[0]
        c, heard = cer(wav, sr, text)
        sf.write(f"{out}/{name}-gold-{j}.wav", wav, sr)
        print(f"  {name} sentence {j}: CER {c*100:.1f}% {len(wav)/sr:.1f}s in {time.time()-t:.1f}s | {heard}", flush=True)
