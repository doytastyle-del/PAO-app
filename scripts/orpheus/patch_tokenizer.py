"""Copies the model folder for conversion, its tokenizer less `<|audio|>`
(id 156939), the one token past the model's 156939-row vocabulary, which
llama.cpp's converter refuses and nothing in a read uses. The weights are
linked, not copied.

    python -I patch_tokenizer.py <model dir> <out dir>
"""
import json, os, sys

src, dst = sys.argv[1:3]
os.makedirs(dst, exist_ok=True)
for name in os.listdir(src):
    if name.endswith((".safetensors", ".json", ".jinja")) and name not in ("tokenizer.json", "tokenizer_config.json", "special_tokens_map.json"):
        target = os.path.join(dst, name)
        if not os.path.exists(target):
            os.symlink(os.path.realpath(os.path.join(src, name)), target)
t = json.load(open(os.path.join(src, "tokenizer.json")))
t["added_tokens"] = [a for a in t["added_tokens"] if a["id"] < 156939]
json.dump(t, open(os.path.join(dst, "tokenizer.json"), "w"), ensure_ascii=False)
for name in ("tokenizer_config.json", "special_tokens_map.json"):
    data = json.load(open(os.path.join(src, name)))
    if name == "tokenizer_config.json" and "added_tokens_decoder" in data:
        data["added_tokens_decoder"] = {k: v for k, v in data["added_tokens_decoder"].items() if int(k) < 156939}
    for key, value in list(data.items()):
        if isinstance(value, list):
            data[key] = [v for v in value if v != "<|audio|>" and not (isinstance(v, dict) and v.get("content") == "<|audio|>")]
        elif value == "<|audio|>" or (isinstance(value, dict) and value.get("content") == "<|audio|>"):
            del data[key]
    json.dump(data, open(os.path.join(dst, name), "w"), ensure_ascii=False)
print("patched", dst)
