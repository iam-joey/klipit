"""Writes RNNoise's own trained model as the text file ffmpeg's `arnndn` filter reads: how models/rnnoise.rnnn was made.

The input is src/rnn_data.c of https://github.com/xiph/rnnoise at tag v0.1.1 (BSD-3-Clause, models/RNNOISE-LICENSE.txt).

    python3 scripts/rnnoise_model.py rnn_data.c models/rnnoise.rnnn
"""

import re
import sys

source = re.sub(r"/\*.*?\*/", "", open(sys.argv[1]).read(), flags=re.S)
arrays = {name: [int(n) for n in body.replace("\n", " ").split(",") if n.strip()]
          for name, body in re.findall(r"static const rnn_weight (\w+)\[\d+\] = \{(.*?)\};", source, flags=re.S)}
layers = {name: (kind, [f.strip() for f in body.split(",") if f.strip()])
          for kind, name, body in re.findall(r"static const (DenseLayer|GRULayer) (\w+) = \{(.*?)\};", source, flags=re.S)}
ACTIVATION = {"ACTIVATION_TANH": 0, "ACTIVATION_SIGMOID": 1, "ACTIVATION_RELU": 2}
out = ["rnnoise-nu model file version 1"]
for name in ("input_dense", "vad_gru", "noise_gru", "denoise_gru", "denoise_output", "vad_output"):
    kind, fields = layers[name]
    gru = kind == "GRULayer"
    parts = fields[:3] if gru else fields[:2]
    inputs, neurons, activation = int(fields[-3]), int(fields[-2]), ACTIVATION[fields[-1]]
    weights = [arrays[part] for part in parts if not part.endswith("_bias")]
    bias = arrays[next(part for part in parts if part.endswith("_bias"))]
    assert len(bias) == neurons * (3 if gru else 1), name
    assert len(weights[0]) == inputs * neurons * (3 if gru else 1), name
    out.append(f"{inputs} {neurons} {activation}")
    if gru:
        recurrent = arrays[f"{name}_recurrent_weights"]
        assert len(recurrent) == neurons * neurons * 3, name
        main = arrays[f"{name}_weights"]
        out += [" ".join(map(str, main)), " ".join(map(str, recurrent)), " ".join(map(str, bias))]
    else:
        out += [" ".join(map(str, arrays[f"{name}_weights"])), " ".join(map(str, bias))]
open(sys.argv[2], "w").write("\n".join(out) + "\n")
print("layers written:", len(layers))
