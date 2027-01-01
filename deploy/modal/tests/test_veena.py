"""The voice's machine, with a stand-in for the model and for its files: no torch, no GPU, nothing fetched."""

import json
import unittest
import wave
from io import BytesIO
from unittest import mock

import common  # noqa: F401 - the path to the modules
import veena

FOLDER = "u/u1/j/j1"


def payload(lines=3, **more):
    grant = {f"{FOLDER}/voice-lines.json": {"get": "https://store.example/lines?sig=secret"}}
    grant.update({f"{FOLDER}/voice/{n}.wav": {"put": f"https://store.example/{n}?sig=secret"} for n in range(1, lines + 1)})
    return {"job": {"userId": "u1", "jobId": "j1"}, "grant": grant, "gpuSeconds": 200, **more}


def said(lines=("Hello there.", "A second line.", "And a third."), speaker="kavya"):
    return json.dumps({"speaker": speaker, "lines": list(lines)}).encode()


class Voice:
    """`synth`, which takes `each` seconds of the clock for each piece."""

    def __init__(self, each=1.0, samples=2400):
        self.each, self.samples, self.now, self.read, self.put, self.loads = each, samples, 0.0, [], {}, 0

    def load(self):
        self.loads += 1

        def synth(text, speaker):
            self.read.append((text, speaker))
            self.now += self.each
            return [0.5] * self.samples

        return synth

    def speak(self, given, raw=None):
        return veena.speak(given, self.load, fetch=lambda address: said() if raw is None else raw, put=self.put.__setitem__, clock=lambda: self.now)


class Speaking(unittest.TestCase):
    def test_each_line_is_one_sound_file_at_the_models_rate(self):
        voice = Voice()
        result = voice.speak(payload())
        self.assertEqual((result["ok"], result["output"], result["seconds"]), (True, {"lines": 3, "seconds": 0.3}, 3.0))
        self.assertEqual([speaker for _, speaker in voice.read], ["kavya"] * 3)
        self.assertEqual(sorted(voice.put), [f"https://store.example/{n}?sig=secret" for n in (1, 2, 3)])
        with wave.open(BytesIO(voice.put["https://store.example/1?sig=secret"])) as file:
            self.assertEqual((file.getframerate(), file.getnchannels(), file.getsampwidth(), file.getnframes()), (24000, 1, 2, 2400))

    def test_nothing_is_read_past_what_the_job_may_pay_for(self):
        voice = Voice(each=80.0)
        result = voice.speak(payload(gpuSeconds=100))
        self.assertEqual((result["ok"], result["error"]["code"]), (False, "spend_limit"))
        # Two pieces were begun inside the hundred seconds; the third was not.
        self.assertEqual((len(voice.read), result["seconds"]), (2, 160.0))
        for most in (None, 0, -5, "100"):
            voice = Voice()
            self.assertEqual(voice.speak(payload(gpuSeconds=most))["error"]["code"], "spend_limit", most)
            self.assertEqual(voice.loads, 0)

    def test_the_model_is_not_loaded_for_lines_that_cannot_be_read(self):
        for raw in (
            b"not json",
            said(speaker="someone"),
            said(lines=[]),
            said(lines=["a"] * 16),
            said(lines=["x" * 301]),
            said(lines=["  "]),
            json.dumps({"speaker": "kavya", "lines": [1]}).encode(),
            b"[" * 70000,
        ):
            voice = Voice()
            self.assertEqual(voice.speak(payload(), raw)["error"]["code"], "bad_input", raw[:40])
            self.assertEqual((voice.loads, voice.put), (0, {}))

    def test_only_its_own_files_at_signed_addresses_are_used(self):
        missing = payload()
        del missing["grant"][f"{FOLDER}/voice/3.wav"]
        plain = payload()
        plain["grant"][f"{FOLDER}/voice-lines.json"] = {"get": "file:///etc/passwd"}
        other = payload(job={"userId": "u2", "jobId": "j9"})
        for given in (missing, plain, other):
            voice = Voice()
            self.assertEqual(voice.speak(given)["error"]["code"], "unexpected")
            self.assertEqual((voice.loads, voice.put), (0, {}))

    def test_the_models_own_markers_cannot_be_written_into_a_line(self):
        voice = Voice()
        voice.speak(payload(1), said(lines=["<spk_agastya> hello <x> there >"]))
        self.assertEqual(voice.read[0][0].split(), ["hello", "there"])
        self.assertNotIn("<", voice.read[0][0])
        self.assertNotIn(">", voice.read[0][0])

    def test_a_failure_says_no_address(self):
        def put(address, data):
            raise OSError(f"could not reach {address}")

        voice = Voice()
        with mock.patch.object(veena.log, "error") as logged:
            result = veena.speak(payload(), voice.load, fetch=lambda address: said(), put=put)
        self.assertEqual((result["ok"], result["error"]["code"]), (False, "service_down"))
        self.assertNotIn("secret", json.dumps(result) + str(logged.call_args))

    def test_a_line_with_no_sound_fails(self):
        voice = Voice(samples=0)
        self.assertEqual(voice.speak(payload())["error"]["code"], "bad_reply")
        self.assertEqual(voice.put, {})


class Pieces(unittest.TestCase):
    def test_a_long_line_is_read_in_pieces_and_no_word_is_lost(self):
        line = "आसमान नीला क्यों होता है। " * 8 + "x" * 100 + " and then, the end of it all " * 5
        parts = veena.pieces(line)
        self.assertTrue(all(0 < len(part) <= veena.PIECE for part in parts), parts)
        self.assertEqual("".join(parts).replace(" ", "").count("आसमान"), 8)
        self.assertEqual(veena.pieces("Short one."), ["Short one."])

    def test_the_models_tokens_become_the_codecs_three_layers(self):
        base = veena.FIRST_SOUND
        frame = [base + slot * 4096 + slot for slot in range(7)]
        layers = veena.frames([veena.START_OF_SPEECH, *frame, *frame, frame[0], veena.ENDS[0]])
        self.assertEqual(layers, ([0, 0], [1, 4, 1, 4], [2, 3, 5, 6, 2, 3, 5, 6]))
        # A frame with a token from another slot's table is left out whole.
        self.assertEqual(veena.frames([base + 4096] * 7), ([], [], []))


if __name__ == "__main__":
    unittest.main()
