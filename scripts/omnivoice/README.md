# OmniVoice for PAO

How the `omnivoice-int8` model folder that `src/crates/concat-speech/src/omnivoice.rs`
reads was made, on 2026-11-30, from `k2-fsa/OmniVoice` (Hugging Face revision
`3fc979d1cd72492cd679c5ac2611e0d7ac047ba1`). OmniVoice's weights are
CC BY-NC 4.0: what is made from them is for videos that sell nothing.

Environment: Python 3.12, `torch==2.8.0`, `torchaudio==2.8.0`, `omnivoice`
(PyPI, 0.2.x), `transformers` 5.x, `onnx`, `onnxruntime` 1.32, `tokenizers`,
`soundfile`, `librosa`, and for the scoring
`bayartsogt/wav2vec2-large-xlsr-mongolian` (Apache-2.0). OmniVoice's weights
come as safetensors: nothing is unpickled.

1. **The voices.** `make_presets.py <omnivoice dir> <recogniser dir> <out dir>
   <sentences file>`: four designed takes each of a woman's and a man's voice
   (`female, young adult`, `male, young adult`) reading one Mongolian
   sentence, the clearest kept as the voice's prompt (`nu.npz`, `nam.npz`:
   codes, text, loudness), and the test sentences read through the official
   cloning path. Their codes became `omnivoice_voices.rs` (Saran, seed 1;
   Bat, seed 0).
2. **The backbone.** `export_backbone.py <omnivoice dir> <preset.npz> <out
   dir>`: embeddings, the 28 Qwen3 layers with the bidirectional mask the
   official `generate()` passes, and the audio heads, as one graph
   (`input_ids` `[B,8,S]`, `audio_mask` `[B,S]`, `attention_mask` `[B,1,S,S]`
   to `logits` `[B,8,S,1025]`), checked against PyTorch on a real step (max
   difference 4e-4, every argmax the same).
3. **Quantised.** `quantize.py <fp32> <out>`: `omnivoice.onnx`, 616 690 679
   bytes.
4. **The decoder.** `export_decoder.py <omnivoice dir> <preset.npz> <out dir>`:
   the Higgs Audio v2 tokenizer's `decode`, codes `[1,8,T]` to 24 kHz audio,
   checked against PyTorch (max difference 2e-6): `decoder.onnx`,
   86 504 250 bytes.
5. `tokenizer.json` is OmniVoice's own, unchanged.

`read_onnx.py` is the whole read in Python on the ONNX files, the reference
the Rust port was written against (16 steps, guidance run apart from the
prompt).

Measured on an M5, three Mongolian sales lines, character error rate as the
Mongolian wav2vec2 recogniser hears it (a person reading scores about 9-10%):

| Reading | Woman | Man |
|---|---|---|
| Official PyTorch, 32 steps | 6.4% | 9.9% |
| ONNX `f32`, 16 steps | 5.8% | 10.5% |
| ONNX int8 per channel, 16 steps (shipped) | 8.2% | 11.7% |
| Meta MMS (`facebook/mms-tts-mon`), for scale | 28.7% | |

About 1.4 s of reading a second of speech on the CPU. The digests in
`omnivoice.rs` are of the files made then; an export with other library
versions may differ in its bytes.
