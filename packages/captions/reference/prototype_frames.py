"""Draws a clip file's captions and title with the PROTOTYPE's code (prototype/engine/render.py), for comparing.

Usage (from prototype/): uv run python ../packages/captions/reference/prototype_frames.py <clip.json> <out folder>

For each caption style it writes <out>/<style>/groups.json (every caption group: its words, when it is on
screen, how big its picture is) and the block pictures, and the same for the hook title. It uses the prototype's
own fonts (Helvetica Neue, Avenir Next, Futura Condensed, Georgia from macOS), its grouping and its drawing, so
the numbers it writes are the prototype's.

The prototype speaks of a host (white) and a guest (yellow); here a part with speaker "right" is the guest.
Frames are snapped to 25 per second, as the prototype did.
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "prototype" / "engine"))
import render  # noqa: E402

# the prototype's style names for ours; bold has two (podcast and gaming)
STYLES = {
    "speaker_colour": ["speaker_colour"],
    "plain": ["band_plain"],
    "bold": ["bold_keyword", "gaming_bold"],
    "minimal": ["minimal"],
    "glow": ["glow"],
}


def prototype_clip(clip):
    """A clip spec in the prototype's format, from a clip file."""
    parts = clip["parts"]
    speaker = [[p["start"], "guest" if p.get("speaker") == "right" else "host"] for p in parts]
    lines = clip["hook"]["lines"]
    words = [w for line in lines for w in line.split()]
    accent = []
    run = []
    for i, w in enumerate(words):  # the prototype highlights phrases; ours highlights word numbers: one phrase per run
        if i in clip["hook"]["highlight"]:
            run.append(w)
        elif run:
            accent.append(" ".join(run)); run = []
    if run:
        accent.append(" ".join(run))
    return {"id": clip["id"], "title": lines, "title_accent": accent, "keywords": clip["captions"]["keywords"],
            "keep": [[k["start"], k["end"]] for k in clip["kept"]], "speaker": speaker, "fixes": {}}


def prototype_words(clip):
    out = []
    for w in clip["words"]:
        fix = w.get("fix")
        if fix and fix["change"] == "removed":
            continue
        out.append({"s": w["start"], "e": w["end"], "w": fix["text"] if fix and fix["change"] == "text" else w["text"]})
    return out


def ink(img):
    box = img.getchannel("A").point(lambda a: 255 if a > 16 else 0).getbbox()
    return list(box) if box else [0, 0, 0, 0]


def main():
    clip = json.loads(Path(sys.argv[1]).read_text())
    out = Path(sys.argv[2])
    spec = prototype_clip(clip)
    render.FPS = 25
    keeps = [(render.snap(a), render.snap(b)) for a, b in spec["keep"]]
    words = render.clip_words(spec, prototype_words(clip), keeps)
    duration = sum(b - a for a, b in keeps)
    for ours, theirs in STYLES.items():
        for name in theirs:
            folder = out / ours / name
            folder.mkdir(parents=True, exist_ok=True)
            result = {"prototype_style": name, "groups": [], "title": None}
            for i, item in enumerate(render.caption_items(spec, name, words)):
                big = 9999
                block, cx, cy, scale = item["make"](big)
                block.save(folder / f"g{i:03d}.png")
                result["groups"].append({"t0": item["t0"], "t1": item["t1"], "ink": ink(block), "size": block.size,
                                         "png": f"g{i:03d}.png", "pop": item["offsets"] != [0]})
            title = render.title_item(spec, name, duration)
            block, cx, cy, scale = title["make"](big)
            block.save(folder / "title.png")
            result["title"] = {"t0": title["t0"], "t1": title["t1"], "ink": ink(block), "size": block.size, "png": "title.png"}
            # the groups' words, as the prototype grouped them: needs the same call the items were made from
            gw = {"speaker_colour": (4, 22), "band_plain": (3, 18), "bold_keyword": (3, 16), "gaming_bold": (3, 14),
                  "minimal": (3, 18), "glow": (4, 20)}[name]
            for g, made in zip(render.group_words(words, *gw), result["groups"]):
                made["words"] = [w["text"] for w in g["words"]]
                made["speaker"] = g["words"][0]["speaker"]
            (folder / "groups.json").write_text(json.dumps(result, indent=1))
            print(name, len(result["groups"]), "groups")


if __name__ == "__main__":
    main()
