"""The voice of a video made from an idea: Veena (maya-research/Veena, Apache-2.0) on a GPU machine of our own.

It is handed no key and no job's files but two kinds, by signed address: it reads `voice-lines.json` (what the `say` step
wrote, its words already judged) and writes one `voice/{n}.wav` a line. The rest of the voice (joining, loudness, word
times) is the `voice` step's.

Nothing heavy is imported until the model is loaded, so the tests run without torch.
"""

from __future__ import annotations

import array
import io
import json
import logging
import re
import time
import urllib.request
import wave
from typing import Callable, List, Optional

import runner

log = logging.getLogger("clipkit.veena")

# The weights, at the revisions looked at. Neither repository's code is run.
MODEL, REVISION = "maya-research/Veena", "8b770f9e69e6b35ef320d4cd70a99a4ab6dd022f"
CODEC, CODEC_REVISION = "hubertsiuzdak/snac_24khz", "d73ad176a12188fcf4f360ba3bf2c2fbbe8f58ec"

SPEAKERS = ("kavya", "agastya", "maitri", "vinaya")
#: As the engine has them (`faceless`): the most lines, and the most of each.
MOST_LINES, MOST_CHARS = 15, 300
MOST_LINES_BYTES = 64 * 1024
#: A line is read in pieces no longer than this: the model is given a limited number of sounds for each.
PIECE = 90
MOST_NEW_TOKENS = 700
RATE = 24_000
#: A word between two pieces of a line, in seconds.
BREATH = 0.12

# Veena's own tokens: the turn around the text, the two that end the speech, and where the sound codes begin.
START_OF_HUMAN, END_OF_HUMAN, START_OF_AI, START_OF_SPEECH = 128259, 128260, 128261, 128257
ENDS = (128258, 128262)
FIRST_SOUND, CODES = 128266, 4096
#: A frame is seven tokens, each from a table of its own: which of the codec's three layers each goes to.
LAYERS = (0, 1, 2, 2, 1, 2, 2)


class Refused(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code


def frames(tokens: List[int]) -> tuple:
    """The codec's three layers of codes from the model's tokens. A frame with a token out of its own table is left out."""
    sounds = [token for token in tokens if FIRST_SOUND <= token < FIRST_SOUND + len(LAYERS) * CODES]
    layers: tuple = ([], [], [])
    for at in range(0, len(sounds) - len(LAYERS) + 1, len(LAYERS)):
        codes = [sounds[at + slot] - FIRST_SOUND - slot * CODES for slot in range(len(LAYERS))]
        if all(0 <= code < CODES for code in codes):
            for layer, code in zip(LAYERS, codes):
                layers[layer].append(code)
    return layers


def pieces(line: str, most: int = PIECE) -> List[str]:
    """`line` in pieces of `most` characters at the most: after a sentence or a comma where it can be, else at a space."""
    parts = []
    for part in re.split(r"(?<=[।.?!,;:])\s+", line.strip()):
        words = part.split()
        while words:
            piece = words.pop(0)[:most]
            while words and len(piece) + 1 + len(words[0]) <= most:
                piece += " " + words.pop(0)
            parts.append(piece)
    joined: List[str] = []
    for part in parts:
        if joined and len(joined[-1]) + 1 + len(part) <= most:
            joined[-1] += " " + part
        else:
            joined.append(part)
    return joined


def wav(samples: List[float]) -> bytes:
    """16-bit mono at the model's rate."""
    pcm = array.array("h", (int(max(-1.0, min(1.0, sample)) * 32767) for sample in samples))
    file = io.BytesIO()
    with wave.open(file, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(pcm.tobytes())
    return file.getvalue()


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def _open(request):
    return urllib.request.build_opener(_NoRedirect).open(request, timeout=60)


def _fetch(address: str) -> bytes:
    with _open(urllib.request.Request(address)) as answer:
        return answer.read(MOST_LINES_BYTES + 1)


def _put(address: str, data: bytes) -> None:
    request = urllib.request.Request(address, data=data, method="PUT", headers={"Content-Type": "audio/wav"})
    with _open(request) as answer:
        answer.read(1024)


def _address(grant: dict, key: str, method: str) -> str:
    address = ((grant.get(key) or {}).get(method)) or ""
    if not address.startswith("https://"):
        raise Refused("unexpected", "The voice was not given its files.")
    return address


def _lines(raw: bytes) -> tuple:
    """(speaker, lines) of `voice-lines.json`, which is checked as the engine checks it."""
    try:
        said = json.loads(raw) if len(raw) <= MOST_LINES_BYTES else None
    except (ValueError, RecursionError):
        said = None
    said = said if isinstance(said, dict) else {}
    speaker, lines = said.get("speaker"), said.get("lines")
    if (
        speaker not in SPEAKERS
        or not isinstance(lines, list)
        or not 1 <= len(lines) <= MOST_LINES
        or not all(isinstance(line, str) and line.strip() and len(line) <= MOST_CHARS for line in lines)
    ):
        raise Refused("bad_input", "What is to be read aloud could not be used.")
    # The model's own markers cannot be typed into a line.
    return speaker, [re.sub(r"<[^<>]*>|[<>]", " ", line) for line in lines]


def speak(payload: dict, load: Callable[[], Callable], fetch=_fetch, put=_put, clock=time.monotonic) -> dict:
    """Reads the job's lines aloud. `load()` gives `synth(text, speaker) -> samples`. Answers as a step does (`runner`),
    and starts no piece after `payload["gpuSeconds"]`: what the job may still pay for."""
    began = clock()
    try:
        job, grant = payload.get("job") or {}, payload.get("grant") or {}
        folder = f"u/{job.get('userId')}/j/{job.get('jobId')}"
        most = payload.get("gpuSeconds")
        if not isinstance(most, (int, float)) or most <= 0:
            raise Refused("spend_limit", "This video reached the most that may be spent on it.")
        speaker, lines = _lines(fetch(_address(grant, f"{folder}/voice-lines.json", "get")))
        targets = [_address(grant, f"{folder}/voice/{n}.wav", "put") for n in range(1, len(lines) + 1)]
        synth = load()
        total = 0.0
        for line, target in zip(lines, targets):
            samples: List[float] = []
            for piece in pieces(line):
                if clock() - began > most:
                    raise Refused("spend_limit", "This video reached the most that may be spent on it.")
                spoken = synth(piece, speaker)
                if not len(spoken):
                    raise Refused("bad_reply", "The voice could not read a line.")
                if samples:
                    samples.extend([0.0] * int(BREATH * RATE))
                samples.extend(spoken)
            total += len(samples) / RATE
            put(target, wav(samples))
        return {"ok": True, "output": {"lines": len(lines), "seconds": round(total, 2)}, "error": None, "oom": False, "seconds": clock() - began}
    except Refused as error:
        return runner.failed(error.code, str(error), clock() - began)
    except Exception as error:  # noqa: BLE001 - the orchestrator takes an answer, not a traceback with a signed address in it
        name = type(error).__name__
        # Only the kind of the error: its words may hold an address.
        log.error("the voice failed: %s", name)
        oom = "OutOfMemory" in name
        return runner.failed("out_of_memory" if oom else "service_down", "The voice could not be made.", clock() - began, oom=oom)


def _model() -> Callable:
    """Veena and its codec on the GPU."""
    import torch
    from snac import SNAC
    from transformers import AutoModelForCausalLM, AutoTokenizer

    tokenizer = AutoTokenizer.from_pretrained(MODEL, revision=REVISION)
    model = AutoModelForCausalLM.from_pretrained(MODEL, revision=REVISION, torch_dtype=torch.bfloat16, device_map="cuda").eval()
    codec = SNAC.from_pretrained(CODEC, revision=CODEC_REVISION).eval().to("cuda")

    def synth(text: str, speaker: str) -> List[float]:
        words = tokenizer.encode(f"<spk_{speaker}> {text}", add_special_tokens=False)
        prompt = torch.tensor([[START_OF_HUMAN, *words, END_OF_HUMAN, START_OF_AI, START_OF_SPEECH]], device="cuda")
        with torch.inference_mode():
            out = model.generate(
                prompt,
                attention_mask=torch.ones_like(prompt),
                max_new_tokens=min(int(len(text) * 1.3) * 7 + 21, MOST_NEW_TOKENS),
                do_sample=True,
                temperature=0.4,
                top_p=0.9,
                repetition_penalty=1.05,
                eos_token_id=list(ENDS),
                pad_token_id=ENDS[0],
            )
            layers = frames(out[0, prompt.shape[1] :].tolist())
            if not layers[0]:
                return []
            codes = [torch.tensor([layer], dtype=torch.int32, device="cuda") for layer in layers]
            return codec.decode(codes).squeeze().clamp(-1, 1).float().cpu().tolist()

    return synth


_loaded: Optional[Callable] = None


def loaded() -> Callable:
    """The model, loaded once in a container."""
    global _loaded
    if _loaded is None:
        _loaded = _model()
    return _loaded


def download() -> str:
    """The command that puts the weights in the image, so that no container fetches them."""
    get = "; ".join(f'd("{repo}", revision="{revision}")' for repo, revision in ((MODEL, REVISION), (CODEC, CODEC_REVISION)))
    return f"python -c 'from huggingface_hub import snapshot_download as d; {get}'"
