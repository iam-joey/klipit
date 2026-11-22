"""Fast checks of the engine's timing and caption logic. No video is rendered."""
import render


def test_swear_words_keep_first_letter():
    assert render.mask_swears("fucking") == "f***ing"
    assert render.mask_swears("Shit!") == "S***!"
    assert render.mask_swears("Hello") == "Hello"


def test_source_time_maps_onto_the_clip_clock():
    keeps = [(10.0, 20.0), (30.0, 40.0)]
    assert render.out_time(15.0, keeps) == 5.0
    assert render.out_time(35.0, keeps) == 15.0
    assert render.out_time(25.0, keeps) is None          # that moment was cut out


def _words(*items):
    return [{"w": w, "s": s, "e": e} for w, s, e in items]


def test_split_money_and_hyphen_tokens_are_joined():
    clip = {"speaker": [[0.0, "guest"]], "fixes": {}}
    words = _words(("like", 0.0, 0.2), ("$10", 0.3, 0.5), (",000", 0.5, 0.8), ("stick", 1.0, 1.2), ("-up.", 1.2, 1.4))
    texts = [w["text"] for w in render.clip_words(clip, words, [(0.0, 5.0)])]
    assert texts == ["like", "$10,000", "stick-up."]


def test_fixes_replace_or_remove_words_and_cut_words_are_dropped():
    clip = {"speaker": [[0.0, "guest"]], "fixes": {"0.30": "died", "0.60": ""}}
    words = _words(("He", 0.0, 0.2), ("tied", 0.3, 0.5), ("um", 0.6, 0.7), ("again.", 0.8, 1.0), ("Later", 9.0, 9.3))
    texts = [w["text"] for w in render.clip_words(clip, words, [(0.0, 5.0)])]
    assert texts == ["He", "died", "again."]


def test_caption_groups_break_at_sentence_ends_and_speaker_changes():
    ws = [
        {"text": "That", "t0": 0.0, "t1": 0.2, "speaker": "host"},
        {"text": "works.", "t0": 0.2, "t1": 0.5, "speaker": "host"},
        {"text": "Does", "t0": 0.6, "t1": 0.8, "speaker": "host"},
        {"text": "it", "t0": 0.8, "t1": 0.9, "speaker": "guest"},
    ]
    groups = [[w["text"] for w in g["words"]] for g in render.group_words(ws, 4, 30)]
    assert groups == [["That", "works."], ["Does"], ["it"]]


def test_segments_split_at_camera_cuts_and_gaps_are_removed():
    shots = [
        {"start": 0.0, "end": 12.0, "people": [{"cx": 900, "cy": 400, "h": 300, "share": 1.0}]},
        {"start": 12.0, "end": 60.0, "people": [{"cx": 700, "cy": 400, "h": 300, "share": 1.0}]},
    ]
    clip = {"keep": [[10.0, 14.0], [20.0, 22.0]], "speaker": [[10.0, "guest"]], "zooms": []}
    keeps, segs, duration = render.build_segments(clip, shots)
    assert [(s["s"], s["e"]) for s in segs] == [(10.0, 12.0), (12.0, 14.0), (20.0, 22.0)]
    assert duration == 6.0
    assert [s["out"] for s in segs] == [0.0, 2.0, 4.0]
