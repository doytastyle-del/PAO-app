# Orpheus Mongolian for PAO

How the `orpheus-mn-q8` folder that `src/crates/concat-speech/src/orpheus.rs`
reads was made, on 2026-12-01, from
[`Dorjzodovsuren/MongolianTTS_elevenlabs_v6`](https://huggingface.co/Dorjzodovsuren/MongolianTTS_elevenlabs_v6)
(revision `b8883656181c98c310eaddbf4301db4796a56855`): an Orpheus 3B (Llama 3.2)
its author taught Mongolian, in one voice, Bataa (a man's).

**Licences.** Its author licenses it Apache-2.0, and its card says it was
trained on synthetic speech only, made to match ElevenLabs' Mongolian;
ElevenLabs' terms do not allow their speech to train models, so PAO says
beside it to check before using it to sell. Orpheus is Canopy Labs'
(Apache-2.0), on Meta's Llama 3.2 under the Llama 3.2 Community License
(Built with Llama; the licence and the acceptable use policy go in the
folder). SNAC (`hubertsiuzdak/snac_24khz`) is MIT; llama.cpp is MIT.

Environment: Python 3.12, `torch==2.8.0`, `transformers==5.0.0`,
`snac==1.2.1`, `sentencepiece`, `onnx`, `onnxruntime`, and llama.cpp at
commit `171527522610996f5f0acf12334e185156ca8f44` (its `convert_hf_to_gguf.py`,
its `gguf-py`, its `llama-quantize`). SNAC's `pytorch_model.bin` imports only
tensors and an `OrderedDict` (checked before loading).

1. `patch_tokenizer.py <model dir> <patched dir>`: the tokenizer less
   `<|audio|>`, the one token past the model's vocabulary.
2. `python convert_hf_to_gguf.py <patched dir> --outtype f16 --outfile orpheus-mn-f16.gguf`,
   then `llama-quantize orpheus-mn-f16.gguf orpheus-mn-q8_0.gguf Q8_0`
   (3 516 426 976 bytes). The patched `tokenizer.json` (12 171 183 bytes) goes
   in the folder too; the prompt's ids are tokenized in Rust from it.
3. `export_snac.py <snac dir> <out dir>`: SNAC's decoder (codes of its three
   layers to 24 kHz audio) in ONNX, `snac_decoder.onnx` (52 579 436 bytes), its
   code-to-latent step rewritten so every length stays dynamic, checked
   against PyTorch with the noise blocks silenced (max difference 4e-6).
4. `scripts/build-llama-server.sh` builds the static llama-server PAO.app
   carries.

`speak_transformers.py` reads as the model's own demo does (Spaces
`Dorjzodovsuren/Mongolian_TTS_Orpheus_3b`); `speak_llama_server.py` reads
through llama-server, the reference the Rust port follows.

Measured on an M5, a five-sentence advert (17 s), character error rate as
the Mongolian wav2vec2 recogniser `bayartsogt/wav2vec2-large-xlsr-mongolian`
hears it (a person reading scores about 9-10%):

| Reading | Size | Speed | Error |
|---|---|---|---|
| transformers on the GPU (MPS), bf16 | 6.6 GB | 13 tokens/s, 103 s | 9.5% |
| llama-server, Q8_0 (shipped) | 3.5 GB | 34 tokens/s, 40 s | 5.8% |
| llama-server, Q6_K | 2.7 GB | 42 tokens/s, 34 s | 9.1% |
| llama-server, Q4_K_M | 2.1 GB | 52 tokens/s, 28 s | 12.0% |
| OmniVoice int8 (CC BY-NC), for scale | 0.7 GB | | 7.9% (woman), 11.6% (man) |
