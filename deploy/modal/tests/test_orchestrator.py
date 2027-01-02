import json
import os
import subprocess
import sys
import threading
import time
import unittest
from unittest import mock

import common
import orchestrator
import sizes
from events import Cancelled


def ok(output, seconds=2.0):
    return {"ok": True, "output": output, "error": None, "oom": False, "seconds": seconds}


def no(code, oom=False):
    return {"ok": False, "output": None, "error": {"code": code, "message": f"it was {code}", "fix": None}, "oom": oom, "seconds": 1.0}


class Backend:
    """Answers each step from a script: `fail[(function, clip or step)]` is what goes wrong there."""

    def __init__(self, fail=None, clips=3, width=1920, cached=False):
        self.fail, self.clips, self.width, self.cached = fail or {}, clips, width, cached
        self.calls, self.closed, self.payloads, self.asked = [], False, [], []
        #: What each look at the job's files finds: (bytes, removed), or None when the look fails; the last one for all after it.
        self.sweeps, self.swept = [(0, 0)], 0
        #: What `weigh` finds of an edit, over a small one of this video.
        self.weighed = {}

    #: How many sweeps were told that the job had ended.
    ended_sweeps = 0

    def trusted(self, step, payload):
        if step == "sweep":
            self.ended_sweeps += bool(payload.get("ended"))
            found = self.sweeps[min(self.swept, len(self.sweeps) - 1)]
            self.swept += 1
            if found is None:
                return no("service_down")
            return ok({"bytes": found[0], "removed": found[1]})
        if step == "weigh":
            if self.weighed is None:
                return no("service_down")
            return ok({"span": 30, "jumps": 0, "width": self.width, "height": self.width * 9 // 16, "replan": False, **self.weighed})
        self.asked.append((step, payload.get("mode")))
        if payload.get("mode") == "take":
            return ok({"hit": True, "video": {"width": self.width, "height": self.width * 9 // 16}, "transcriptCached": True} if self.cached else {"hit": False})
        if step == "spent":
            return ok({"usage": [{"kind": "speech", "provider": "fake", "units": 3, "costUsd": 0.02}]})
        return ok({"kept": True})

    def grant(self, step, payload):
        return {f"{step}-{payload.get('clip') or 'job'}": {"get": "x"}}

    def run(self, function, step, payload):
        which = payload.get("clip") or step
        piece = payload.get("piece")
        if piece:
            which = f"{piece['kind']}{piece.get('n') or ''}"
        self.calls.append((function, which))
        self.payloads.append(payload)
        if (function, which) in self.fail:
            return self.fail[(function, which)]
        usage = [{"kind": "llm", "provider": "fake", "units": 1, "costUsd": 0.01}]
        if step == "fetch":
            return ok({"video": {"width": self.width, "height": self.width * 9 // 16}, "transcriptCached": self.cached, "usage": []})
        if step == "pick":
            return ok({"clips": [{"n": n} for n in range(1, self.clips + 1)], "usage": usage})
        if step == "render":
            return ok({"n": which, "title": "t" * 400, "seconds": 30.0, "key": f"{which}.mp4", "usage": []})
        return ok({"usage": []})

    def running(self):
        return common.InTurn(self)


def run(backend, send=None, **more):
    events = []

    def keep(event):
        events.append(event)
        if send:
            send(event)

    return orchestrator.run_job(common.job(**more), backend, keep), events


def told(events):
    return [(e["type"], e.get("step")) for e in events]


class Compute(unittest.TestCase):
    def test_a_machine_costs_what_was_asked_for_or_what_was_used_whichever_is_more(self):
        asked = 100 * (2 * sizes.USD_PER_CORE_SECOND + 3 * sizes.USD_PER_GIB_SECOND)
        self.assertAlmostEqual(sizes.compute_cost("render", 100), asked)
        self.assertAlmostEqual(sizes.compute_cost("render", 100, cpu_seconds=50, memory_mb=100), asked)
        self.assertAlmostEqual(
            sizes.compute_cost("render", 100, cpu_seconds=350, memory_mb=4096),
            350 * sizes.USD_PER_CORE_SECOND + 4 * 100 * sizes.USD_PER_GIB_SECOND,
        )

    def test_a_jobs_usage_adds_the_compute_of_every_step_from_what_was_measured(self):
        class Measured(Backend):
            def run(self, function, step, payload):
                return {**super().run(function, step, payload), "seconds": 10.0, "cpuSeconds": 100.0, "peakMemoryMb": 4096}

        outcome, events = run(Measured())
        told_cost = sum(line["costUsd"] for event in events for line in event.get("usage") or [] if line["kind"] == "compute")
        # fetch, transcript, pick, three renders and finish.
        functions = ["fetch", "transcript", "pick", "render", "render", "render", "finish"]
        self.assertEqual(outcome["status"], "done")
        self.assertAlmostEqual(told_cost, sum(sizes.compute_cost(f, 10, 100, 4096) for f in functions), places=5)


class SecondTries(unittest.TestCase):
    def test_a_step_with_no_bigger_machine_fails_and_its_usage_is_told(self):
        backend = Backend({("finish", "finish"): no("out_of_memory", oom=True)})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "finish", "out_of_memory"))
        self.assertEqual([function for function, which in backend.calls if which == "finish"], ["finish"])
        self.assertIn("compute", [line["kind"] for line in events[-1]["usage"]])


def edit_job(**more):
    edit = {"sourcePrefix": "u/u1/j/j0/", "clip": 3, "clipKey": "u/u1/j/j1/edit.json"}
    return {"kind": "edit", "edit": edit, "maxSeconds": 60, **more}


class Edits(unittest.TestCase):
    def test_an_edit_is_one_render_and_the_result_told_as_any_job_is(self):
        backend = Backend()
        outcome, events = run(backend, **edit_job())
        self.assertEqual((outcome["status"], outcome["clips"], outcome["failed"]), ("done", 1, []))
        self.assertEqual(backend.calls, [("render", 1), ("finish", "finish")])
        # Nothing is taken from what many share, or given to it.
        self.assertEqual(backend.asked, [])
        self.assertEqual(backend.payloads[0]["job"]["edit"]["clip"], 3)
        self.assertEqual(
            told(events),
            [("step_started", "render"), ("clip_ready", "render"), ("step_done", "render"), ("step_started", "finish"),
             ("step_done", "finish"), ("done", None)],
        )
        numbers = [e["seq"] for e in events]
        self.assertEqual(numbers, sorted(set(numbers)))
        ready = events[1]
        self.assertEqual((ready["clip"]["n"], ready["clip"]["key"]), (1, "u/u1/j/j1/clips/1.mp4"))
        self.assertEqual([line["kind"] for line in ready["usage"]], ["compute"])

    def test_a_long_edit_and_one_out_of_memory_go_to_the_big_machine(self):
        backend = Backend()
        run(backend, **edit_job(maxSeconds=600))
        self.assertEqual(backend.calls[0], ("render_big", 1))
        backend = Backend({("render", 1): no("out_of_memory", oom=True)})
        outcome, _ = run(backend, **edit_job())
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(backend.calls[:2], [("render", 1), ("render_big", 1)])

    def test_an_edit_that_cannot_be_made_fails_with_what_ran(self):
        backend = Backend({("render", 1): no("too_long_for_credits")})
        outcome, events = run(backend, **edit_job())
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "render", "too_long_for_credits"))
        self.assertEqual(backend.calls, [("render", 1)])
        self.assertIn("compute", [line["kind"] for line in events[-1]["usage"]])

    def test_an_edit_of_a_link_is_billed_the_stretch_it_fetched(self):
        class Fetched(Backend):
            def run(self, function, step, payload):
                answer = super().run(function, step, payload)
                if step == "render":
                    answer["output"]["usage"] = [{"kind": "proxy", "provider": "proxy", "units": 0.8, "costUsd": 0}]
                return answer

        _, events = run(Fetched(), source=LINK, **edit_job(maxSeconds=600))
        self.assertAlmostEqual(sum(l["units"] for e in events for l in e.get("usage") or [] if l["kind"] == "proxy"), 0.8)

    def test_start_job_takes_an_edit_of_the_users_own_earlier_job_only(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **edit_job()}
        job, _ = orchestrator.check_start(body)
        self.assertEqual((job["kind"], job["edit"]), ("edit", body["edit"]))
        plain, _ = orchestrator.check_start({**common.job(), "callbackUrl": "https://api.example/x", "maxSeconds": 60})
        self.assertNotIn("kind", plain)
        self.assertNotIn("edit", plain)
        edit = body["edit"]
        for bad in (
            {"kind": None},
            {"kind": "ai_edit"},
            {"edit": None},
            {"maxSeconds": None},
            {"edit": {**edit, "sourcePrefix": "u/u2/j/j0/"}},
            {"edit": {**edit, "sourcePrefix": "u/u1/j/j1/"}},
            {"edit": {**edit, "sourcePrefix": "u/u1/j/../"}},
            {"edit": {**edit, "sourcePrefix": "u/u1/j/j0"}},
            {"edit": {**edit, "clip": 0}},
            {"edit": {**edit, "clip": True}},
            {"edit": {**edit, "clipKey": "u/u1/j/j0/edit.json"}},
        ):
            with self.assertRaises(ValueError, msg=str(bad)):
                orchestrator.check_start({**body, **bad}, need_max=False)


    def test_an_edits_machine_goes_by_the_work_not_only_the_finished_length(self):
        def first(weighed, **more):
            backend = Backend(**more)
            backend.weighed = weighed
            run(backend, **edit_job(maxSeconds=30))
            return backend.calls[0][0]

        self.assertEqual(first({}), "render")
        self.assertEqual(first({"replan": True}), "render")
        for heavy in ({"span": 900}, {"jumps": 1}, {"replan": True, "span": 120}, {"width": 3840, "height": 2160}, {"span": "x"}, None):
            self.assertEqual(first(heavy), "render_big", heavy)


def ai_job(**more):
    return {"kind": "ai_edit", "ai": {"instruction": "make it punchier"}, "maxSeconds": 41, **more}


class AiEdits(unittest.TestCase):
    """An `ai_edit` job is one step, never a new video."""

    def usage(self, events, kind):
        return [line for event in events for line in event.get("usage") or [] if line["kind"] == kind]

    def test_an_ai_edit_is_one_step_that_is_told_and_paid_for(self):
        class Asked(Backend):
            def run(self, function, step, payload):
                answer = super().run(function, step, payload)
                answer["output"]["usage"] = [{"kind": "ai", "provider": "openrouter", "units": 900, "costUsd": 0.01}]
                return answer

        backend = Asked()
        outcome, events = run(backend, **ai_job())
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(backend.calls, [("aiedit", "aiedit")])
        payload = backend.payloads[0]
        self.assertEqual(payload["instruction"], "make it punchier")
        self.assertFalse({"kind", "ai"} & set(payload["job"]))
        self.assertEqual(told(events), [("step_started", "aiedit"), ("step_done", "aiedit"), ("done", None)])
        numbers = [e["seq"] for e in events]
        self.assertEqual(numbers, sorted(set(numbers)))
        self.assertEqual([line["costUsd"] for line in self.usage(events, "ai")], [0.01])
        self.assertTrue(self.usage(events, "compute"))

    def test_an_ai_edit_that_fails_still_says_what_it_cost(self):
        for code, tries in (("bad_reply", 1), ("took_too_long", 2)):
            backend = Backend({("aiedit", "aiedit"): no(code)})
            outcome, events = run(backend, **ai_job())
            self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "aiedit", code))
            self.assertEqual(len(backend.calls), tries)
            self.assertIn(("spent", None), backend.asked)
            self.assertEqual(events[-1]["type"], "failed")
            self.assertEqual({line["kind"] for line in events[-1]["usage"]} & {"speech", "compute"}, {"speech", "compute"})

    def test_an_ai_edit_cancelled_while_it_runs_still_says_what_it_cost(self):
        class Paid(Backend):
            def run(self, function, step, payload):
                answer = super().run(function, step, payload)
                answer["output"]["usage"] = [{"kind": "ai", "provider": "openrouter", "units": 900, "costUsd": 0.01}]
                return answer

        def cancel(event):
            if event["type"] == "step_done":
                raise Cancelled()

        outcome, events = run(Paid(), cancel, **ai_job())
        self.assertEqual(outcome["status"], "cancelled")
        self.assertEqual([line["costUsd"] for line in self.usage(events, "ai")], [0.01])

    def test_start_job_takes_an_instruction_and_nothing_else_for_an_ai_edit(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **ai_job()}
        job, _ = orchestrator.check_start(body)
        self.assertEqual((job["kind"], job["ai"]), ("ai_edit", {"instruction": "make it punchier"}))
        self.assertNotIn("edit", job)
        # Motion graphics only where the API says so, and the step is told.
        on = {"instruction": "add motion graphics", "motion": True}
        self.assertEqual(orchestrator.check_start({**body, "ai": on})[0]["ai"], on)
        self.assertNotIn("motion", orchestrator.check_start({**body, "ai": {**on, "motion": "yes"}})[0]["ai"])
        backend = Backend()
        run(backend, **ai_job(ai=on))
        self.assertEqual((backend.payloads[0]["instruction"], backend.payloads[0]["motion"]), ("add motion graphics", True))
        for bad in (
            {"ai": None},
            {"ai": {"instruction": ""}},
            {"ai": {"instruction": "x" * 501}},
            {"ai": {"instruction": 3}},
            {"kind": None},
            {"kind": "clips"},
            {"edit": {"clip": 1}},
        ):
            with self.assertRaises(ValueError, msg=str(bad)):
                orchestrator.check_start({**body, **bad})


def auto_job(**more):
    upload = {"type": "upload", "key": "u/u1/uploads/a1/video.mp4"}
    return {"kind": "edit_full", "source": upload, "autoEdit": {"strength": "strong", "format": "16:9"}, "maxSeconds": 600, **more}


class AutoEdits(unittest.TestCase):
    """An `edit_full` job: a whole recording is made tight by `clean`, and rendered once. Nothing is picked."""

    def test_the_longest_recording_is_the_one_the_api_and_the_engine_read(self):
        self.assertEqual(orchestrator.longest_recording(), 901)
        body = {**common.job(), **auto_job(), "callbackUrl": "https://api.example/x"}
        for seconds in (900, 901):
            self.assertEqual(orchestrator.check_start({**body, "maxSeconds": seconds})[0]["maxSeconds"], seconds)
        with self.assertRaises(ValueError):
            orchestrator.check_start({**body, "maxSeconds": 902})

    def test_a_recording_is_fetched_heard_cleaned_and_rendered_on_the_big_machine(self):
        backend = Backend()
        outcome, events = run(backend, **auto_job())
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(
            backend.calls,
            [("fetch", "fetch"), ("transcript", "transcript"), ("clean", "clean"), ("render_big", 1), ("finish", "finish")],
        )
        self.assertEqual(backend.payloads[2]["job"]["autoEdit"], {"strength": "strong", "format": "16:9"})
        self.assertEqual(
            told(events),
            [("step_started", "fetch"), ("step_done", "fetch"), ("step_started", "transcript"), ("step_done", "transcript"),
             ("step_started", "clean"), ("step_done", "clean"), ("step_started", "render"), ("clip_ready", "render"),
             ("step_done", "render"), ("step_started", "finish"), ("step_done", "finish"), ("done", None)],
        )
        numbers = [e["seq"] for e in events]
        self.assertEqual(numbers, sorted(set(numbers)))

    def test_b_roll_asked_for_is_found_after_the_cutting_and_the_video_says_what_it_has(self):
        asked = {"autoEdit": {"format": "16:9", "broll": True}}
        output = {"n": 1, "title": "t", "seconds": 5.0, "key": "1.mp4", "usage": [], "broll": 3}
        backend = Backend({("render_big", 1): ok(output)})
        outcome, events = run(backend, **auto_job(**asked))
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(backend.calls[2:4], [("clean", "clean"), ("broll", "broll")])
        self.assertEqual(told(events)[6:8], [("step_started", "broll"), ("step_done", "broll")])
        self.assertEqual(next(e["clip"] for e in events if e["type"] == "clip_ready")["broll"], 3)
        # Only a count of inserts is passed on.
        for said in (9, -1, "3", True, None):
            _, events = run(Backend({("render_big", 1): ok({**output, "broll": said})}), **auto_job(**asked))
            self.assertNotIn("broll", next(e["clip"] for e in events if e["type"] == "clip_ready"), said)

    def test_a_video_whose_b_roll_fails_is_still_made_and_the_try_is_told(self):
        backend = Backend({("broll", "broll"): no("service_down")})
        outcome, events = run(backend, **auto_job(autoEdit={"format": "9:16", "broll": True}))
        self.assertEqual(outcome["status"], "done")
        self.assertIn(("spent", None), backend.asked)
        self.assertIn(("render_big", 1), backend.calls)
        self.assertIn(("step_done", "broll"), told(events))
        self.assertNotIn("failed", [e["type"] for e in events])

    def test_b_roll_is_not_looked_for_unless_asked(self):
        for asked in ({"format": "16:9"}, {"broll": False}, None):
            backend = Backend()
            run(backend, **auto_job(autoEdit=asked))
            self.assertNotIn(("broll", "broll"), backend.calls)

    def test_a_long_recording_joined_from_several_files_is_fetched_on_the_big_machine(self):
        source = {"type": "upload", "key": "u/u1/uploads/j1/joined.mp4", "takes": ["u/u1/uploads/a1/video.mp4", "u/u1/uploads/a2/video.mp4"]}
        # Long, or short and heavy (4K, HDR).
        for seconds, load, machine in ((600, None, "fetch_big"), (120, None, "fetch"), (120, 900, "fetch_big"), (120, 200, "fetch")):
            backend = Backend()
            told = []
            grant = backend.grant
            backend.grant = lambda step, payload: told.append(payload["job"]) or grant(step, payload)
            outcome, _ = run(backend, **auto_job(source=source, maxSeconds=seconds, **({} if load is None else {"takesLoad": load})))
            self.assertEqual((outcome["status"], backend.calls[0]), ("done", (machine, "fetch")), (seconds, load))
            # No step is told it: a step refuses a job with a field it does not know.
            self.assertFalse(any("takesLoad" in job for job in told))

    def test_a_recording_ended_early_tells_the_api_how_much_of_it_the_video_is_of(self):
        for said, told_of in ((7.04, 7.04), (None, None), ("7", None), (-1, None)):
            output = {"n": 1, "title": "t", "seconds": 5.0, "key": "1.mp4", "usage": [], **({} if said is None else {"recordingSeconds": said})}
            _, events = run(Backend({("render_big", 1): ok(output)}), **auto_job())
            clip = next(e["clip"] for e in events if e["type"] == "clip_ready")
            self.assertEqual(clip.get("recordingSeconds"), told_of, said)

    def test_a_clean_that_fails_still_says_what_the_model_cost(self):
        backend = Backend({("clean", "clean"): no("too_long")})
        outcome, events = run(backend, **auto_job())
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "clean", "too_long"))
        self.assertIn(("spent", None), backend.asked)
        self.assertNotIn(("render_big", 1), backend.calls)

    def test_the_step_is_told_to_write_the_faces_only_when_the_api_says_it_reads_them(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **auto_job()}
        self.assertIs(orchestrator.check_start({**body, "docFaces": True})[0]["docFaces"], True)
        for said in ({}, {"docFaces": False}, {"docFaces": "yes"}):
            self.assertNotIn("docFaces", orchestrator.check_start({**body, **said})[0])

    def test_start_job_takes_the_clean_style_the_api_sends(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **auto_job()}
        asked = {**body["autoEdit"], "style": "clean"}
        self.assertEqual(orchestrator.check_start({**body, "autoEdit": asked})[0]["autoEdit"], asked)
        for bad in ("loud", True, {"look": "clean"}):
            with self.assertRaises(ValueError, msg=bad):
                orchestrator.check_start({**body, "autoEdit": {**body["autoEdit"], "style": bad}})

    def test_start_job_takes_an_upload_and_its_settings_only(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **auto_job()}
        job, _ = orchestrator.check_start(body)
        self.assertEqual((job["kind"], job["autoEdit"]), ("edit_full", {"strength": "strong", "format": "16:9"}))
        self.assertNotIn("edit", job)
        self.assertNotIn("autoEdit", orchestrator.check_start({**body, "autoEdit": None})[0])
        # The person's name for the file goes on to the steps: the video is titled by it.
        named = {**body, "source": {**body["source"], "name": "My talk.mp4"}}
        self.assertEqual(orchestrator.check_start(named)[0]["source"]["name"], "My talk.mp4")
        for switch in ("motion", "broll"):
            for on in (True, False):
                asked = {**body["autoEdit"], switch: on}
                self.assertEqual(orchestrator.check_start({**body, "autoEdit": asked})[0]["autoEdit"], asked)
        for bad in (
            {"source": {"type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ"}},
            {"autoEdit": "strong"},
            {"autoEdit": {"strength": "hard"}},
            {"autoEdit": {"format": "1:1"}},
            {"autoEdit": {"captions": True}},
            {"autoEdit": {"motion": "yes"}},
            {"autoEdit": {"motion": 1}},
            {"autoEdit": {"broll": "yes"}},
            {"edit": {"clip": 1}},
            {"ai": {"instruction": "x"}},
            {"kind": "clips"},
        ):
            with self.assertRaises(ValueError, msg=str(bad)):
                orchestrator.check_start({**body, **bad})


class InPieces(unittest.TestCase):
    """An `edit_full` job long enough to be rendered in pieces: `weigh` says how many."""

    PICTURES = [("segment", "picture1"), ("segment", "picture2"), ("segment", "picture3")]

    def backend(self, fail=None, pieces=3):
        backend = Backend(fail)
        backend.weighed = {"pieces": pieces}
        return backend

    def test_the_pictures_the_sound_and_the_preview_are_made_side_by_side_and_then_joined(self):
        backend = self.backend()
        outcome, events = run(backend, **auto_job())
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 1))
        self.assertEqual(
            backend.calls[3:],
            [("render", "sound"), ("render", "preview"), *self.PICTURES, ("render", "join"), ("finish", "finish")],
        )
        self.assertEqual([p["piece"] for p in backend.payloads if p.get("piece", {}).get("kind") == "picture"][1], {"kind": "picture", "n": 2, "of": 3})
        self.assertEqual(
            told(events)[6:],
            [("step_started", "render"), ("clip_ready", "render"), ("step_done", "render"), ("step_started", "finish"), ("step_done", "finish"), ("done", None)],
        )
        numbers = [e["seq"] for e in events]
        self.assertEqual(numbers, sorted(set(numbers)))
        # Every run's machine is counted: sound, preview, three pictures and the join.
        render = [line for e in events if e.get("step") == "render" for line in e.get("usage") or [] if line["kind"] == "compute"]
        self.assertAlmostEqual(sum(line["units"] for line in render), 6 * backend.run("finish", "finish", {"job": {}})["seconds"], places=2)

    def test_a_preview_that_fails_is_done_without(self):
        backend = self.backend({("render", "preview"): no("unexpected")})
        outcome, events = run(backend, **auto_job())
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(backend.calls.count(("render", "preview")), 1)
        self.assertIn(("clip_ready", "render"), told(events))

    def test_a_piece_that_runs_out_of_memory_goes_to_the_big_machine_and_one_that_fails_twice_ends_the_job(self):
        backend = self.backend({("segment", "picture2"): no("unexpected", oom=True)})
        outcome, _ = run(backend, **auto_job())
        self.assertEqual(outcome["status"], "done")
        self.assertIn(("render_big", "picture2"), backend.calls)

        backend = self.backend({("segment", "picture2"): no("service_down")})
        outcome, events = run(backend, **auto_job())
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "render", "service_down"))
        self.assertEqual(backend.calls.count(("segment", "picture2")), 2)
        self.assertNotIn(("render", "join"), backend.calls)
        self.assertTrue(backend.closed)
        self.assertNotIn(("clip_ready", "render"), told(events))

    def test_a_recording_not_worth_cutting_up_or_not_weighed_is_rendered_in_one(self):
        for found in (0, 1, 99, "3", None):
            backend = self.backend(pieces=found)
            outcome, _ = run(backend, **auto_job())
            self.assertEqual(outcome["status"], "done")
            self.assertIn(("render_big", 1), backend.calls)
            self.assertNotIn(("segment", "picture1"), backend.calls)


class StoppedPieces(unittest.TestCase):
    """Pieces that go on until they are stopped, each on a thread of its own as on Modal."""

    def backend(self, fails=None):
        class Going(Backend):
            def running(self):
                def begin(function, step, payload, told):
                    stopped = threading.Event()
                    kind = f"{payload['piece']['kind']}{payload['piece'].get('n') or ''}"

                    def wait():
                        if kind == fails:
                            time.sleep(0.2)
                            return {"ok": False, "output": None, "error": {"code": "unexpected", "message": "x", "fix": None}, "oom": False, "seconds": 0.2}
                        stopped.wait(30)
                        raise RuntimeError("stopped")

                    return wait, stopped.set

                return orchestrator.Running(begin)

        backend = Going()
        backend.weighed = {"pieces": 3}
        return backend

    def units(self, events):
        return sum(line["units"] for e in events if e["type"] == "failed" for line in e.get("usage") or [] if line["kind"] == "compute")

    def test_the_ones_stopped_when_a_piece_fails_twice_are_counted_by_the_clock(self):
        backend = self.backend(fails="picture2")
        outcome, events = run(backend, **auto_job())
        self.assertEqual(outcome["status"], "failed")
        # The two tries, and four other runs that had gone for as long as both took.
        self.assertGreater(self.units(events), 2 * 0.2 + 4 * 0.35)
        self.assertEqual(backend.ended_sweeps, 1)

    def test_a_job_stopped_by_a_heartbeat_does_not_wait_for_a_piece_to_end(self):
        def send(event):
            events.append(event)
            if event["type"] == "heartbeat":
                raise Cancelled()

        events, backend, began = [], self.backend(), time.monotonic()
        with mock.patch.object(orchestrator, "HEARTBEAT_SECONDS", 0.3):
            outcome, _ = run(backend, send, **auto_job())
        self.assertEqual(outcome["status"], "cancelled")
        self.assertLess(time.monotonic() - began, 10)
        self.assertEqual(events[-1]["type"], "failed")
        self.assertGreater(self.units(events), 0)
        self.assertEqual(backend.ended_sweeps, 1)


class Heartbeats(unittest.TestCase):
    def slow(self):
        class Slow(Backend):
            def run(self, function, step, payload):
                if step == "transcript":
                    time.sleep(0.5)
                return super().run(function, step, payload)

        return Slow()

    def test_a_job_says_it_is_at_work_while_a_step_runs_and_says_no_more_when_it_ends(self):
        with mock.patch.object(orchestrator, "HEARTBEAT_SECONDS", 0.1):
            outcome, events = run(self.slow())
            beats = [e for e in events if e["type"] == "heartbeat"]
            time.sleep(0.3)
        self.assertEqual(outcome["status"], "done")
        self.assertGreaterEqual(len(beats), 2)
        self.assertEqual(set(beats[0]), {"jobId", "ts", "seq", "type"})
        self.assertEqual(len([e for e in events if e["type"] == "heartbeat"]), len(beats))

    def test_a_job_told_to_stop_by_the_answer_to_a_heartbeat_starts_nothing_more(self):
        def send(event):
            if event["type"] == "heartbeat":
                raise Cancelled()

        backend = self.slow()
        with mock.patch.object(orchestrator, "HEARTBEAT_SECONDS", 0.1):
            outcome, _ = run(backend, send)
        self.assertEqual(outcome["status"], "cancelled")
        self.assertNotIn(("pick", "pick"), backend.calls)
        self.assertEqual([step for _, step in backend.calls if isinstance(step, int)], [])


class Broll(unittest.TestCase):
    """A `broll` job is one step over the edit document, never a new video."""

    def test_finding_broll_is_one_step_that_is_told_and_paid_for(self):
        class Asked(Backend):
            def run(self, function, step, payload):
                answer = super().run(function, step, payload)
                answer["output"]["usage"] = [{"kind": "ai", "provider": "openrouter", "units": 900, "costUsd": 0.01}]
                return answer

        backend = Asked()
        outcome, events = run(backend, kind="broll", maxSeconds=41)
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(backend.calls, [("broll", "broll")])
        self.assertNotIn("kind", backend.payloads[0]["job"])
        self.assertNotIn("instruction", backend.payloads[0])
        self.assertEqual(told(events), [("step_started", "broll"), ("step_done", "broll"), ("done", None)])
        self.assertEqual([line["costUsd"] for e in events for line in e.get("usage") or [] if line["kind"] == "ai"], [0.01])

    def test_broll_that_fails_still_says_what_it_cost(self):
        for code, tries in (("bad_reply", 1), ("took_too_long", 2), ("no_key", 2)):
            backend = Backend({("broll", "broll"): no(code)})
            outcome, _ = run(backend, kind="broll", maxSeconds=41)
            self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "broll", code))
            self.assertEqual(len(backend.calls), tries, code)
            self.assertIn(("spent", None), backend.asked)

    def test_suggesting_hooks_is_one_step_and_takes_nothing_beside_it(self):
        backend = Backend()
        outcome, events = run(backend, kind="hooks", maxSeconds=41)
        self.assertEqual((outcome["status"], backend.calls), ("done", [("hooks", "hooks")]))
        self.assertEqual(told(events), [("step_started", "hooks"), ("step_done", "hooks"), ("done", None)])
        body = {**common.job(), "callbackUrl": "https://api.example/x", "kind": "hooks", "maxSeconds": 41}
        self.assertEqual(orchestrator.check_start(body)[0]["kind"], "hooks")
        with self.assertRaises(ValueError):
            orchestrator.check_start({**body, "ai": {"instruction": "x"}})

    def test_start_job_takes_a_broll_job_with_nothing_beside_it(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", "kind": "broll", "maxSeconds": 41}
        job, _ = orchestrator.check_start(body)
        self.assertEqual(job["kind"], "broll")
        self.assertFalse({"edit", "ai"} & set(job))
        for bad in ({"edit": {"clip": 1}}, {"ai": {"instruction": "x"}}, {"maxSeconds": None}):
            with self.assertRaises(ValueError, msg=str(bad)):
                orchestrator.check_start({**body, **bad})

    def test_an_edit_brings_only_the_users_own_footage_and_logo(self):
        body = {**common.job(), "callbackUrl": "https://api.example/x", **edit_job()}

        def taken(assets):
            return orchestrator.check_start({**body, "edit": {**body["edit"], "assets": assets}})[0]["edit"].get("assets")

        good = {
            "broll_pexels_7": "u/u1/broll/broll_pexels_7.mp4",
            "broll_up_0123456789abcdef": "u/u1/broll/broll_up_0123456789abcdef.mp4",
            "brand_logo": "u/u1/brand/logo-0123456789abcdef.png",
        }
        self.assertEqual(taken(good), good)
        self.assertIsNone(taken({}))
        for asset, key in (
            ("broll_pexels_7", "u/u2/broll/broll_pexels_7.mp4"),
            ("broll_pexels_7", "u/u1/broll/other.mp4"),
            ("broll_pexels_7", "gallery/broll_pexels_7.mp4"),
            ("broll_pexels_7", "https://videos.pexels.com/7.mp4"),
            ("broll_pexels_7", 7),
            ("talk", "u/u1/broll/talk.mp4"),
            ("brand_logo", "u/u2/brand/logo-0123456789abcdef.png"),
            ("brand_logo", "u/u1/brand/logo-0123456789abcdef.svg"),
            ("brand_logo", "u/u1/brand/logo-0123456789abcdef.png\n"),
            ("broll_../x", "u/u1/broll/broll_../x.mp4"),
        ):
            with self.assertRaises(ValueError, msg=f"{asset} {key!r}"):
                taken({asset: key})
        for bad in ([], "x", {f"broll_{n}": f"u/u1/broll/broll_{n}.mp4" for n in range(41)}):
            with self.assertRaises(ValueError):
                taken(bad)


class Orchestrator(unittest.TestCase):
    def test_a_job_goes_through_the_steps_and_says_so(self):
        outcome, events = run(Backend())
        self.assertEqual(outcome["status"], "done")
        self.assertEqual(
            told(events),
            [("step_started", "fetch"), ("step_done", "fetch"), ("step_started", "transcript"), ("step_done", "transcript"),
             ("step_started", "pick"), ("step_done", "pick"), ("step_started", "render"), ("clip_ready", "render"),
             ("clip_ready", "render"), ("clip_ready", "render"), ("step_done", "render"), ("step_started", "finish"),
             ("step_done", "finish"), ("done", None)],
        )
        numbers = [e["seq"] for e in events]
        self.assertEqual(numbers, sorted(set(numbers)))
        for event in events:
            self.assertEqual(event["jobId"], "j1")
            self.assertLess(abs(event["ts"] - time.time()), 5)
        ready = [e for e in events if e["type"] == "clip_ready"]
        self.assertEqual([e["clip"]["n"] for e in ready], [1, 2, 3])
        self.assertEqual({line["provider"] for line in ready[0]["usage"]}, {"modal"})

    def test_out_of_memory_runs_again_on_the_bigger_machine(self):
        backend = Backend({("render", 2): no("out_of_memory", oom=True)})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 3))
        self.assertIn(("render_big", 2), backend.calls)
        self.assertEqual([e["clip"]["n"] for e in events if e["type"] == "clip_ready"], [1, 3, 2])

    def test_one_clip_that_cannot_be_made_does_not_lose_the_others(self):
        backend = Backend({("render", 2): no("crashed")})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["clips"], outcome["failed"]), ("done", 2, [2]))
        self.assertEqual(backend.calls.count(("render", 2)), 2)
        render_done = next(e for e in events if e["type"] == "step_done" and e["step"] == "render")
        self.assertTrue(render_done["usage"])

    def test_no_clip_at_all_fails_the_job_and_the_event_stays_small(self):
        backend = Backend({("render", n): no("crashed") for n in range(1, 61)}, clips=60)
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"]), ("failed", "render"))
        self.assertEqual(events[-1]["type"], "failed")
        self.assertEqual(events[-1]["error"]["code"], "crashed")
        self.assertEqual(len(events[-1]["usage"]), 1)

    def test_a_final_failure_is_not_tried_again(self):
        backend = Backend({("fetch", "fetch"): no("too_long_for_credits")})
        outcome, events = run(backend, maxSeconds=60)
        self.assertEqual(outcome["status"], "failed")
        self.assertEqual(backend.calls, [("fetch", "fetch")])
        self.assertEqual(backend.payloads[0]["job"]["maxSeconds"], 60)
        self.assertEqual((events[-1]["type"], events[-1]["step"], events[-1]["error"]["code"]), ("failed", "fetch", "too_long_for_credits"))
        # What the refused fetch cost is still told.
        self.assertGreater(events[-1]["usage"][0]["costUsd"], 0)

    # SECURITY-REVIEW-errors.md, E2.
    def test_a_link_fetch_that_failed_still_bills_what_it_took_through_the_proxy(self):
        _, events = run(Backend({("fetch", "fetch"): no("blocked")}), source=LINK)
        self.assertIn("proxy", [line["kind"] for line in events[-1]["usage"]])

    def proxy_told(self, backend, send=None, **more):
        _, events = run(backend, send, **more)
        return sum(line["units"] for event in events for line in event.get("usage") or [] if line["kind"] == "proxy")

    def test_a_failed_link_step_bills_the_most_that_was_seen_of_it_each_try(self):
        least = orchestrator.PROXY_GB_FAILED
        # `blocked` is tried twice.
        self.assertAlmostEqual(self.proxy_told(Backend({("fetch", "fetch"): no("blocked")}), source=LINK), 2 * least)
        said = {**no("private"), "usage": [{"kind": "proxy", "units": 0.2}]}
        self.assertAlmostEqual(self.proxy_told(Backend({("fetch", "fetch"): said}), source=LINK), 0.2)
        stopped = {**no("private"), "proxied": True, "proxyBytes": 3 * 10**8}
        self.assertAlmostEqual(self.proxy_told(Backend({("fetch", "fetch"): stopped}), source=LINK), 0.3)
        # No proxy, or an upload: nothing went through one.
        direct = {**no("private"), "proxied": False}
        self.assertEqual(self.proxy_told(Backend({("fetch", "fetch"): direct}), source=LINK), 0)
        self.assertEqual(self.proxy_told(Backend({("fetch", "fetch"): no("blocked")})), 0)

    def test_the_api_says_whether_there_is_a_proxy_and_its_price(self):
        said = {**ok({"video": {}, "usage": [{"kind": "proxy", "units": 0.2}]})}
        dear = {"on": True, "usdPerGb": 10}
        _, events = run(Backend({("fetch", "fetch"): said}), source=LINK, proxy=dear)
        lines = [line for event in events for line in event.get("usage") or [] if line["kind"] == "proxy"]
        self.assertAlmostEqual(sum(line["costUsd"] for line in lines), 2.0)
        self.assertEqual(self.proxy_told(Backend({("fetch", "fetch"): said}), source=LINK, proxy={"on": False, "usdPerGb": 10}), 0)

    def test_renders_that_failed_or_were_stopped_by_a_cancel_bill_the_proxy_too(self):
        least = orchestrator.PROXY_GB_FAILED

        def cancel(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        # One failed before the clip that was ready, and one was still to come when the job was cancelled.
        self.assertAlmostEqual(self.proxy_told(Backend({("render", 1): no("bad_file")}), cancel, source=LINK), 2 * least)

    def test_every_step_is_handed_the_addresses_of_its_own_files(self):
        backend = Backend()
        run(backend)
        handed = [list(payload["grant"]) for payload in backend.payloads]
        self.assertEqual(
            handed,
            [["fetch-job"], ["transcript-job"], ["pick-job"], ["render-1"], ["render-2"], ["render-3"], ["finish-job"]],
        )

    def test_cancelled_while_rendering_stops_the_renders_and_only_tells_what_they_cost(self):
        backend = Backend()

        def send(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        outcome, events = run(backend, send)
        self.assertEqual(outcome["status"], "cancelled")
        self.assertTrue(backend.closed)
        self.assertEqual([e["type"] for e in events[-2:]], ["clip_ready", "failed"])
        self.assertEqual({line["kind"] for line in events[-1]["usage"]}, {"compute"})
        self.assertNotIn(("finish", "finish"), backend.calls)

    def test_cancelled_at_a_step_runs_nothing_after_it(self):
        backend = Backend()

        def send(event):
            if event.get("step") == "pick":
                raise Cancelled()

        self.assertEqual(run(backend, send)[0]["status"], "cancelled")
        self.assertNotIn(("pick", "pick"), backend.calls)

    def test_a_shared_copy_needs_no_machine_and_4k_takes_the_big_one(self):
        backend = Backend(cached=True, width=3840)
        outcome, events = run(backend, source=LINK)
        self.assertEqual(outcome["status"], "done")
        self.assertEqual([which for _, which in backend.calls], ["pick", 1, 2, 3, "finish"])
        self.assertIn(("render_big", 1), backend.calls)
        self.assertEqual(backend.asked, [("cache", "take")])
        self.assertEqual(told(events)[:4], [("step_started", "fetch"), ("step_done", "fetch"), ("step_started", "transcript"), ("step_done", "transcript")])

    def test_what_was_heard_is_shared_for_a_link_and_never_for_an_upload(self):
        backend = Backend()
        run(backend, source=LINK)
        self.assertEqual(backend.asked, [("cache", "take"), ("cache", "keep")])
        backend = Backend()
        run(backend)
        self.assertEqual(backend.asked, [])

    def test_the_jobs_files_are_looked_at_after_each_step_and_their_size_is_told_once(self):
        backend = Backend()
        backend.sweeps = [(10**9, 0), (2 * 10**9, 0)]
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], backend.swept), ("done", 5))
        stored = [(e["type"], line["units"], line["costUsd"]) for e in events for line in e.get("usage") or [] if line["kind"] == "storage"]
        self.assertEqual(stored, [("done", 2.0, 2 * sizes.USD_PER_STORED_GB)])

    def test_a_job_whose_files_grow_too_large_fails(self):
        backend = Backend()
        backend.sweeps = [(10**6, 0), (10**11, 1), (10**6, 0)]
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"]), ("failed", "transcript"))
        self.assertNotIn(("pick", "pick"), backend.calls)
        self.assertIn(("storage", 100.0), [(line["kind"], line["units"]) for line in events[-1]["usage"]])

    @mock.patch.object(orchestrator, "SWEEP_PAUSE", 0)
    def test_a_job_whose_files_cannot_be_looked_at_fails(self):
        backend = Backend()
        backend.sweeps = [None]
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "fetch", "service_down"))
        self.assertNotIn(("transcript", "transcript"), backend.calls)
        self.assertNotIn(("done", None), told(events))
        # Tried again before giving up, and once more on the way out.
        self.assertEqual(backend.swept, 2 * orchestrator.SWEEP_TRIES)
        self.assertTrue(events[-1]["usage"])

    @mock.patch.object(orchestrator, "SWEEP_PAUSE", 0)
    def test_one_look_that_fails_is_tried_again(self):
        backend = Backend()
        backend.sweeps = [None, (10**6, 0)]
        self.assertEqual(run(backend)[0]["status"], "done")

    def test_what_a_failed_step_paid_for_is_still_told(self):
        backend = Backend({("transcript", "transcript"): no("out_of_memory", oom=True), ("transcript_big", "transcript"): no("crashed")})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"]), ("failed", "transcript"))
        self.assertIn(("speech", 0.02), [(line["kind"], line["costUsd"]) for line in events[-1]["usage"]])

    def test_what_went_through_the_proxy_is_priced_here_and_held_to_a_limit(self):
        backend = Backend(clips=20)
        said = {"kind": "proxy", "provider": "x", "units": 100.0, "costUsd": 999.0}
        plain = backend.run

        def with_proxy(function, step, payload):
            result = plain(function, step, payload)
            if step in ("fetch", "render"):
                result["output"]["usage"] = [said]
            return result

        backend.run = with_proxy
        _, events = run(backend)
        lines = [line for event in events for line in event.get("usage") or [] if line["kind"] == "proxy"]
        self.assertAlmostEqual(sum(line["units"] for line in lines), orchestrator.PROXY_GB_PER_JOB)
        self.assertAlmostEqual(sum(line["costUsd"] for line in lines), orchestrator.PROXY_GB_PER_JOB * sizes.USD_PER_PROXY_GB)


class Telling(Backend):
    """Its `pick` tells of `lines` as it goes, on each try."""

    def __init__(self, lines=({"n": 1}, {"n": 2}), **more):
        super().__init__(**more)
        self.lines = list(lines)

    def tells(self, step, payload):
        return self.lines if step == "pick" else []


class ClipsWhilePicking(unittest.TestCase):
    def test_a_told_clip_is_rendered_at_once_and_only_once(self):
        # Only a number of a clip the job may have starts anything, whatever else a line says.
        odd = [{"n": 0}, {"n": 4}, {"n": "3"}, {"n": True}, {"n": 2.0}, {}, {"n": 1, "title": "x"}]
        backend = Telling([{"n": 1}, {"n": 1}, *odd])
        outcome, events = run(backend, options={"maxClips": 3})
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 3))
        self.assertEqual([which for _, which in backend.calls], ["fetch", "transcript", 1, "pick", 2, 3, "finish"])
        self.assertEqual(
            told(events)[4:11],
            [("step_started", "pick"), ("step_started", "render"), ("clip_ready", "render"), ("step_done", "pick"),
             ("clip_ready", "render"), ("clip_ready", "render"), ("step_done", "render")],
        )
        self.assertEqual(len({e["seq"] for e in events}), len(events))

    def test_a_caption_told_after_its_clip_goes_with_the_clip(self):
        backend = Telling([{"n": 1}, {"n": 1, "post": "A caption #clips" + "x" * 5000}, {"n": 2}, {"n": 2, "post": ["not words"]}])
        outcome, events = run(backend)
        self.assertEqual(outcome["status"], "done")
        clips = {e["clip"]["n"]: e["clip"] for e in events if e["type"] == "clip_ready"}
        self.assertEqual((clips[1]["post"][:16], len(clips[1]["post"])), ("A caption #clips", 4000))
        self.assertIsNone(clips[2]["post"])
        self.assertEqual(sorted(which for _, which in backend.calls if type(which) is int), [1, 2, 3])

    def test_a_caption_told_after_its_clip_was_made_is_in_the_jobs_result(self):
        # The picking is still going when the render ends: its caption comes after.
        class Late(common.InTurn):
            def next(self):
                key, clip, result = super().next()
                if result is not None and key == 1:
                    self.heard.append(("pick", {"n": 1, "post": "A late caption"}, None))
                return key, clip, result

        backend = Telling([{"n": 1}])
        backend.running = lambda: Late(backend)
        self.assertEqual(run(backend)[0]["status"], "done")
        finished = next(payload for payload, (_, which) in zip(backend.payloads, backend.calls) if which == "finish")
        self.assertEqual(finished["clips"][0]["post"], "A late caption")

    def test_a_clip_told_early_may_come_on_top_of_the_clips_asked_for(self):
        backend = Telling([{"n": 1}], clips=4)
        outcome, _ = run(backend, options={"maxClips": 3})
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 4))
        backend = Backend(clips=7)
        outcome, _ = run(backend, options={"maxClips": 3})
        self.assertEqual((outcome["status"], outcome["step"]), ("failed", "pick"))

    def test_a_second_try_of_pick_tells_the_same_clips_and_they_are_not_started_again(self):
        backend = Telling(fail={("pick", "pick"): no("out_of_memory", oom=True)})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 3))
        self.assertIn(("pick_big", "pick"), backend.calls)
        self.assertEqual(sorted(which for _, which in backend.calls if type(which) is int), [1, 2, 3])

    def test_a_pick_that_fails_after_clips_keeps_them_and_ends_partial(self):
        backend = Telling(fail={("pick", "pick"): no("crashed")})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("partial", "pick", "partial"))
        self.assertEqual([e["clip"]["n"] for e in events if e["type"] == "clip_ready"], [1, 2])
        self.assertEqual((events[-1]["type"], events[-1]["error"]["code"]), ("failed", "partial"))
        # No other render is started, no finish, and what the picking paid for is told.
        self.assertEqual([which for _, which in backend.calls if type(which) is int], [1, 2])
        self.assertNotIn(("finish", "finish"), backend.calls)
        said = [(line["kind"], line["costUsd"]) for event in events for line in event.get("usage") or []]
        self.assertEqual(said.count(("speech", 0.02)), 1)

    def test_a_pick_that_fails_with_no_clip_made_fails_with_its_own_error(self):
        backend = Telling(fail={("pick", "pick"): no("spend_limit"), ("render", 1): no("bad_file"), ("render", 2): no("bad_file")})
        outcome, _ = run(backend)
        self.assertEqual((outcome["status"], outcome["error"]["code"]), ("failed", "spend_limit"))

    def test_a_cancel_while_picking_stops_it_and_then_counts_what_it_paid_for(self):
        backend = Telling()

        def send(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        plain = backend.trusted
        backend.trusted = lambda step, payload: (self.assertTrue(backend.closed) if step == "spent" else None) or plain(step, payload)
        outcome, events = run(backend, send)
        self.assertEqual(outcome["status"], "cancelled")
        self.assertNotIn(("pick", "pick"), backend.calls)
        self.assertEqual(events[-1]["type"], "failed")
        self.assertIn(("speech", 0.02), [(line["kind"], line["costUsd"]) for line in events[-1]["usage"]])

    def test_a_pick_that_had_ended_when_the_cancel_came_is_billed_what_it_said(self):
        said = {"kind": "ai", "provider": "fake", "units": 1, "costUsd": 0.07}

        class Ended(common.InTurn):
            def close(self):
                ended = {"pick": ok({"clips": [], "usage": [said]})} if self.waiting else {}
                self.waiting = []
                return ended

        backend = Telling()
        backend.running = lambda: Ended(backend)

        def send(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        _, events = run(backend, send)
        costs = [(line["kind"], line["costUsd"]) for line in events[-1]["usage"]]
        self.assertIn(("ai", 0.07), costs)
        # It told of its own cost: nothing is asked for a second time.
        self.assertNotIn(("speech", 0.02), costs)


class Ahead(unittest.TestCase):
    """The first clip's render, begun before the clip is certain."""

    LIKELY = {"n": 1, "likely": "cut-a"}

    def made(self, events):
        return [e["clip"]["n"] for e in events if e["type"] == "clip_ready"]

    def renders(self, backend):
        return [which for _, which in backend.calls if type(which) is int]

    def run_ahead(self, lines, last=False, **more):
        """A job whose `pick` tells of `lines`: at once, or with `last` only when the renders going have ended."""

        class Last(common.InTurn):
            def next(self):
                if any(step != "pick" for _, _, step, _ in self.waiting):
                    heard, self.heard = self.heard, [line for line in self.heard if "likely" in line[1]]
                    if not self.heard:
                        result = super().next()
                        self.heard = heard
                        return result
                    self.heard = heard
                return super().next()

        backend = Telling(lines, clips=2)
        running = (Last if last else common.InTurn)(backend)
        backend.running = lambda: running
        outcome, events = run(backend, **more)
        return backend, running, outcome, events

    def test_the_same_cut_stands_and_is_rendered_once(self):
        for last in (False, True):
            backend, running, outcome, events = self.run_ahead([self.LIKELY, {"n": 1, "cut": "cut-a"}], last)
            self.assertEqual((outcome["status"], outcome["clips"], running.cancelled), ("done", 2, []), last)
            self.assertEqual((self.renders(backend), self.made(events)), ([1, 2], [1, 2]), last)
            self.assertEqual(told(events).count(("step_started", "render")), 1)

    def test_another_cut_is_rendered_again_and_the_early_one_is_paid_for_but_not_told(self):
        for last in (False, True):
            backend, running, outcome, events = self.run_ahead([self.LIKELY, {"n": 1, "cut": "cut-b"}], last)
            self.assertEqual((outcome["status"], outcome["clips"]), ("done", 2), last)
            # Still going, it is cancelled; ended, there is nothing to cancel.
            self.assertEqual(running.cancelled, [] if last else [1], last)
            self.assertEqual((self.renders(backend), self.made(events)), ([1, 1, 2] if last else [1, 2], [1, 2]), last)
            self.assertEqual(told(events).count(("step_started", "render")), 1)
            compute = sum(line["units"] for e in events for line in e.get("usage") or [] if line["kind"] == "compute")
            self.assertGreaterEqual(compute, 10.0 if last else 8.0)

    def test_a_job_cancelled_as_the_early_clip_is_told_of_counts_its_render_once(self):
        def cancel(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        def compute(lines):
            _, _, outcome, events = self.run_ahead(lines, True, send=cancel)
            self.assertEqual(outcome["status"], "cancelled")
            return sum(line["units"] for e in events for line in e.get("usage") or [] if line["kind"] == "compute")

        # Ahead of the word on it or not, the one render is what is paid for.
        self.assertAlmostEqual(compute([self.LIKELY, {"n": 1, "cut": "cut-a"}]), compute([{"n": 1, "cut": "cut-a"}]), delta=0.5)

    def test_a_clip_the_picking_never_names_is_rendered_again_when_it_has_ended(self):
        backend, running, outcome, events = self.run_ahead([self.LIKELY], True)
        self.assertEqual((outcome["status"], self.renders(backend), self.made(events)), ("done", [1, 1, 2], [1, 2]))
        finished = next(payload for payload, (_, which) in zip(backend.payloads, backend.calls) if which == "finish")
        self.assertEqual([clip["n"] for clip in finished["clips"]], [1, 2])

    def test_a_pick_that_fails_without_naming_it_tells_of_no_clip(self):
        backend = Telling([self.LIKELY], fail={("pick", "pick"): no("spend_limit")})
        outcome, events = run(backend)
        self.assertEqual((outcome["status"], outcome["error"]["code"], self.made(events)), ("failed", "spend_limit", []))

    def test_a_link_behind_the_proxy_waits_for_the_clip_to_be_certain(self):
        lines = [self.LIKELY, {"n": 1, "cut": "cut-b"}]
        backend, running, _, events = self.run_ahead(lines, source=LINK, proxy={"on": True, "usdPerGb": 4})
        self.assertEqual((running.cancelled, self.renders(backend)), ([], [1, 2]))
        backend, running, _, events = self.run_ahead(lines, source=LINK, proxy={"on": False, "usdPerGb": 4})
        self.assertEqual(running.cancelled, [1])


class Side(unittest.TestCase):
    def test_a_cancelled_step_is_heard_no_more_and_its_key_can_be_taken_again(self):
        release, stopped = threading.Event(), []

        def begin(function, step, payload, told):
            def wait():
                told({"from": payload["which"]})
                if payload["which"] == "old":
                    release.wait(5)
                return ok({"which": payload["which"]})

            return wait, lambda: (stopped.append(payload["which"]), release.set())

        running = orchestrator.Running(begin)
        running.start(1, "render", "render", {"which": "old"})
        self.assertEqual(running.next(), (1, {"from": "old"}, None))
        running.cancel(1)
        running.start(1, "render", "render", {"which": "new"})
        self.assertEqual(running.next(), (1, {"from": "new"}, None))
        self.assertEqual(running.next()[::2], (1, ok({"which": "new"})))
        self.assertEqual((running.close(), stopped), ({}, ["old"]))

    def test_what_steps_say_comes_as_they_say_it_and_closing_stops_the_rest(self):
        release, stopped = threading.Event(), []

        def begin(function, step, payload, told):
            def wait():
                if step == "pick":
                    told({"n": 1})
                if step != "render":
                    release.wait(5)
                return ok({"step": step})

            return wait, lambda: (stopped.append(step), release.set())

        running = orchestrator.Running(begin)
        running.start("pick", "pick", "pick", {})
        self.assertEqual(running.next(), ("pick", {"n": 1}, None))
        running.start(1, "render", "render", {})
        self.assertEqual(running.next()[::2], (1, ok({"step": "render"})))
        self.assertEqual(running.close(), {"pick": ok({"step": "pick"})})
        self.assertEqual(stopped, ["pick"])
        self.assertEqual(running.close(), {})


IDEA = {"language": "en", "seconds": 30, "maxLines": 8, "maxWords": 85, "maxChars": 600}


def faceless_job(kind="faceless", max_usd=0.12, **more):
    words = {"idea": "why the sky is blue"} if kind == "faceless_script" else {"scriptKey": "u/u1/j/j1/script.json"}
    return {"kind": kind, "source": {"type": "faceless"}, "faceless": {**IDEA, **words}, "maxUsd": max_usd, "maxSeconds": 38, **more}


class Making(Backend):
    """The steps of a video from an idea; `once[step]` is what goes wrong the first time only."""

    def __init__(self, fail=None, once=None, lines=5):
        super().__init__(fail)
        self.once, self.lines = dict(once or {}), lines

    def run(self, function, step, payload):
        if step in self.once:
            self.calls.append((function, step))
            self.payloads.append(payload)
            return self.once.pop(step)
        result = super().run(function, step, payload)
        if not result["ok"]:
            return result
        if step == "say":
            return ok({"lines": self.lines, "usage": [{"kind": "ai", "provider": "openrouter", "units": 1, "costUsd": 0.001}]})
        if step == "pictures":
            return ok({"pictures": self.lines, "usage": [{"kind": "pictures", "provider": "fal", "units": self.lines, "costUsd": self.lines * 0.005}]})
        if step == "render":
            return ok({"n": 7, "title": "Why the sky is blue", "seconds": 24.0, "key": "u/u9/x.mp4", "thumbKey": "u/u9/x.jpg", "usage": []})
        return result


def spent_of(events):
    return sum(line.get("costUsd") or 0 for event in events for line in event.get("usage") or [] if line["kind"] != "storage")


class Faceless(unittest.TestCase):
    def test_a_script_job_is_one_step_and_makes_no_clip(self):
        backend = Making()
        outcome, events = run(backend, **faceless_job("faceless_script", 0.03))
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 0))
        self.assertEqual(told(events), [("step_started", "script"), ("step_done", "script"), ("done", None)])
        self.assertEqual(backend.calls, [("script", "script")])
        self.assertEqual(backend.payloads[0]["spentUsd"], 0)

    def test_a_video_is_the_voice_the_pictures_and_one_render(self):
        backend = Making()
        outcome, events = run(backend, **faceless_job())
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 1))
        self.assertEqual(
            told(events),
            [
                ("step_started", "voice"), ("step_done", "voice"), ("step_started", "pictures"), ("step_done", "pictures"),
                ("step_started", "render"), ("clip_ready", "render"), ("step_done", "render"), ("done", None),
            ],
        )
        self.assertEqual(len({event["seq"] for event in events}), len(events))
        self.assertEqual(backend.calls, [("say", "say"), ("speak", "speak"), ("voice", "voice"), ("pictures", "pictures"), ("render", 1)])
        clip = events[5]["clip"]
        # The number and the keys are the job's, whatever the step said.
        self.assertEqual((clip["n"], clip["key"], clip["thumbKey"], clip["score"]), (1, "u/u1/j/j1/clips/1.mp4", "u/u1/j/j1/clips/1.jpg", None))
        # Each step is told what has been spent, which is everything the events tell of.
        spent = [payload["spentUsd"] for payload in backend.payloads if "spentUsd" in payload]
        self.assertEqual(spent, sorted(spent))
        self.assertEqual(spent[0], 0)
        self.assertGreater(spent[-1], 0.025)
        self.assertLessEqual(spent[-1], spent_of(events) + 1e-6)
        speak = backend.payloads[1]
        self.assertTrue(orchestrator.LEAST_SPEAK_SECONDS <= speak["gpuSeconds"] <= sizes.SIZES["speak"].timeout - 30, speak["gpuSeconds"])
        kinds = [line["kind"] for event in events for line in event.get("usage") or []]
        self.assertIn("pictures", kinds)

    def test_the_render_is_given_no_longer_than_the_money_left_pays_for(self):
        for max_usd, most in ((0.12, sizes.SIZES["render"].timeout - 30), (0.075, 500), (0.06, orchestrator.LEAST_RENDER_SECONDS)):
            backend = Making()
            job = orchestrator.Job(common.job(**faceless_job(max_usd=max_usd)), backend, lambda event: None)
            job.told_usd = 0.06
            if max_usd == 0.12:
                job.told_usd = 0.04
            seconds = job.render_seconds()
            self.assertTrue(orchestrator.LEAST_RENDER_SECONDS <= seconds <= most, (max_usd, seconds))
        backend = Making(once={"render": no("crashed")})
        run(backend, **faceless_job())
        given = [payload["machineSeconds"] for (_, which), payload in zip(backend.calls, backend.payloads) if which == 1]
        self.assertTrue(all(orchestrator.LEAST_RENDER_SECONDS <= seconds <= 870 for seconds in given), given)

    def test_the_voices_machine_is_priced_with_its_gpu(self):
        seconds = 100
        self.assertAlmostEqual(
            sizes.compute_cost("speak", seconds),
            seconds * (2 * sizes.USD_PER_CORE_SECOND + 8 * sizes.USD_PER_GIB_SECOND + sizes.USD_PER_GPU_SECOND["L4"]),
        )

    def test_the_voice_is_not_started_without_the_money_for_it(self):
        backend = Making()
        # Enough for the pictures and the rest, and not for a minute and a half of the GPU.
        outcome, events = run(backend, **faceless_job(max_usd=0.06))
        self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", "voice", "spend_limit"))
        self.assertEqual(backend.calls, [("say", "say")])
        self.assertIn("ai", [line["kind"] for line in events[-1]["usage"]])

    def test_a_voice_that_fails_once_is_tried_again_and_twice_fails_the_job(self):
        backend = Making(once={"speak": no("service_down")})
        self.assertEqual(run(backend, **faceless_job())[0]["status"], "done")
        self.assertEqual([which for _, which in backend.calls].count("speak"), 2)
        backend = Making({("speak", "speak"): no("service_down")})
        outcome, events = run(backend, **faceless_job())
        self.assertEqual((outcome["step"], outcome["error"]["code"]), ("voice", "service_down"))
        self.assertEqual([which for _, which in backend.calls], ["say", "speak", "speak"])
        self.assertEqual(events[-1]["step"], "voice")
        # Both runs of the GPU are counted.
        gpu = [line for line in events[-1]["usage"] if line["kind"] == "compute"]
        self.assertGreater(gpu[0]["costUsd"], 2 * sizes.USD_PER_GPU_SECOND["L4"] * 0.9)

    def test_what_may_not_be_made_is_not_tried_again(self):
        for job, step, told_as in (
            (faceless_job("faceless_script", 0.03), "script", "script"),
            (faceless_job(), "say", "voice"),
            (faceless_job(), "pictures", "pictures"),
        ):
            for code in ("not_allowed", "spend_limit", "bad_reply"):
                with self.subTest(step=step, code=code):
                    backend = Making({(step, step): no(code)})
                    outcome, events = run(backend, **job)
                    self.assertEqual((outcome["status"], outcome["step"], outcome["error"]["code"]), ("failed", told_as, code))
                    self.assertEqual([which for _, which in backend.calls].count(step), 1)
                    # What a killed or failed try paid for is asked after and told.
                    self.assertIn(("spent", None), backend.asked)
                    self.assertNotIn("clip_ready", [event["type"] for event in events])

    def test_a_second_try_is_told_what_the_first_one_paid_for(self):
        backend = Making(once={"pictures": no("crashed")})
        self.assertEqual(run(backend, **faceless_job())[0]["status"], "done")
        first, second = [payload["spentUsd"] for (_, which), payload in zip(backend.calls, backend.payloads) if which == "pictures"]
        # `spent` says 0.02 of the first try, and its machine is added.
        self.assertGreater(second, first + 0.02)

    def test_a_render_that_fails_leaves_no_video(self):
        backend = Making({("render", 1): no("bad_file")})
        outcome, events = run(backend, **faceless_job())
        self.assertEqual((outcome["status"], outcome["step"]), ("failed", "render"))
        self.assertNotIn("clip_ready", [event["type"] for event in events])
        self.assertIn("pictures", [which for _, which in backend.calls])


class Start(unittest.TestCase):
    def start(self, body, authorization="Bearer t", local=False):
        began = []
        answer = orchestrator.handle_start(authorization, json.dumps(body).encode(), "t", lambda *what: began.append(what), hosts="api.example.com", local=local)
        return answer[0], began

    def body(self, **more):
        return {**common.job(maxSeconds=600), "callbackUrl": "https://api.example.com/internal/jobs/j1/events", **more}

    def test_the_token_is_needed(self):
        self.assertEqual(self.start(self.body(), authorization="Bearer x"), (401, []))

    def test_the_job_keeps_max_seconds(self):
        status, began = self.start(self.body(maxSeconds=900))
        self.assertEqual((status, began[0][0]["maxSeconds"]), (202, 900))
        for bad in ("900", 0, -1, True, None, float("inf"), float("nan")):
            self.assertEqual(self.start(self.body(maxSeconds=bad))[0], 400, bad)
        self.assertEqual(self.start(self.body(options={"maxClips": 500}))[0], 400)

    def test_the_api_word_on_the_proxy_is_taken_whole_or_not_at_all(self):
        status, began = self.start(self.body(proxy={"on": False, "usdPerGb": 4}))
        self.assertEqual((status, began[0][0]["proxy"]), (202, {"on": False, "usdPerGb": 4}))
        for bad in ({"on": "yes", "usdPerGb": 4}, {"on": True}, {"on": True, "usdPerGb": -1}, True):
            self.assertEqual(self.start(self.body(proxy=bad))[0], 400, bad)

    def test_starts_are_counted(self):
        now = [0.0]
        limit = orchestrator.Limit(2, 60, clock=lambda: now[0])
        self.assertEqual([limit.take() for _ in range(3)], [True, True, False])
        now[0] = 1.0
        self.assertEqual([limit.take() for _ in range(2)], [True, False])

    def test_several_files_are_taken_only_for_a_whole_recording_of_ones_own(self):
        files = ["u/u1/uploads/a1/video.mp4", "u/u1/uploads/a2/video.mov"]
        joined = lambda takes=files, **more: self.body(**{"kind": "edit_full", "source": {"type": "upload", "key": "u/u1/uploads/j1/joined.mp4", "name": "Take 1.mp4", "takes": takes}, **more})
        status, began = self.start(joined())
        self.assertEqual((status, began[0][0]["source"]["takes"]), (202, files))
        self.assertEqual(self.start(joined(takesLoad=540))[1][0][0]["takesLoad"], 540)
        for bad in (
            joined(kind=None),
            joined(takes=files[:1]),
            joined(takes=files[:1] * 2),
            joined(takes=[files[0], "u/u2/uploads/a2/video.mp4"]),
            joined(takes=[files[0], "u/u1/uploads/../../u2/x"]),
            joined(takes=[files[0], "u/u1/uploads/j1/joined.mp4"]),
            joined(takes=[files[0], 5]),
            joined(takes="u/u1/uploads/a1/video.mp4"),
            joined(takes=[f"u/u1/uploads/a{n}/video.mp4" for n in range(11)]),
            joined(takesLoad=-1),
            joined(takesLoad="900"),
            self.body(takesLoad=5),
        ):
            self.assertEqual(self.start(bad), (400, []), bad)

    def test_nothing_of_anyone_else_is_taken(self):
        for more in (
            {"jobId": "../j2"},
            {"r2Prefix": "u/u2/j/j1/"},
            {"source": {"type": "upload", "key": "u/u2/uploads/a1/talk.mp4"}},
            {"source": {"type": "upload", "key": "u/u1/uploads/../../u2/x"}},
            {"callbackUrl": "https://evil.example/internal/jobs/j1/events"},
        ):
            self.assertEqual(self.start(self.body(**more)), (400, []), more)

    def test_a_video_from_an_idea_has_no_source_but_its_words_and_a_limit(self):
        mine = lambda **more: self.body(**{**faceless_job(), **more})
        status, began = self.start(mine())
        job = began[0][0]
        self.assertEqual((status, job["kind"], job["source"], job["maxUsd"], job["faceless"]["scriptKey"]), (202, "faceless", {"type": "faceless"}, 0.12, "u/u1/j/j1/script.json"))
        script = self.body(**faceless_job("faceless_script", 0.03))
        self.assertEqual(self.start(script)[0], 202)
        for more in (
            {"source": {"type": "upload", "key": "u/u1/uploads/a1/talk.mp4"}},
            {"kind": "broll"},
            {"kind": None},
            {"maxUsd": None}, {"maxUsd": 0}, {"maxUsd": 5}, {"maxUsd": "0.1"},
            {"maxSeconds": 600},
            {"faceless": None},
            {"faceless": {**IDEA, "scriptKey": "u/u2/j/j1/script.json"}},
            {"faceless": {**IDEA, "scriptKey": "u/u1/j/j1/script.json", "idea": "two of them"}},
            {"faceless": {**IDEA, "idea": "not a video's"}},
            {"faceless": {**IDEA, "scriptKey": "u/u1/j/j1/script.json", "maxLines": 99}},
            {"faceless": {**IDEA, "scriptKey": "u/u1/j/j1/script.json", "language": "xx"}},
            {"edit": {"clip": 1}},
        ):
            self.assertEqual(self.start(mine(**more)), (400, []), more)

    def test_a_deployment_without_videos_from_an_idea_takes_none(self):
        def start(**more):
            began = []
            raw = json.dumps(self.body(**more)).encode()
            status, _ = orchestrator.handle_start("Bearer t", raw, "t", lambda *what: began.append(what), hosts="api.example.com", faceless=False)
            return status, len(began)

        self.assertEqual(start(**faceless_job()), (400, 0))
        self.assertEqual(start(**faceless_job("faceless_script", 0.03)), (400, 0))
        self.assertEqual(start(), (202, 1))

    def test_the_video_id_hint_is_taken_and_not_used(self):
        status, began = self.start(self.body(videoId="AAAAAAAAAAA"))
        self.assertEqual(status, 202)
        self.assertNotIn("videoId", began[0][0])

    def test_events_go_over_https(self):
        body = self.body(callbackUrl="http://127.0.0.1:8787/x")
        self.assertEqual(self.start(body)[0], 400)
        self.assertEqual(self.start(body, local=True)[0], 202)


class Looks:
    """A backend for `probe`: answers with `result`."""

    def __init__(self, result):
        self.result, self.calls = result, []

    def grant(self, step, payload):
        return {payload["source"]["key"]: {"get": "x"}}

    def run(self, function, step, payload):
        self.calls.append((function, step, payload))
        if isinstance(self.result, Exception):
            raise self.result
        return self.result


LINK = {"type": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}


class Probe(unittest.TestCase):
    def probe(self, result, source=LINK, authorization="Bearer t", raw=None):
        backend = Looks(result)
        raw = json.dumps({"source": source}).encode() if raw is None else raw
        return (*orchestrator.handle_probe(authorization, raw, "t", backend), backend.calls)

    def test_the_answer_is_the_length_title_and_size(self):
        said = {"durationSeconds": 600.0, "title": "A talk", "width": None, "height": 1080, "usage": [], "timings": {}}
        status, body, calls = self.probe(ok(said))
        self.assertEqual((status, body), (200, {"durationSeconds": 600.0, "title": "A talk", "height": 1080}))
        # A link needs nothing of the store.
        self.assertEqual(calls, [("probe_video", "probe", {"source": LINK})])
        upload = {"type": "upload", "key": "u/u1/uploads/a1/talk.mp4"}
        # Who asks is passed on when it is said, and an upload that is not theirs is refused.
        for user, status in (("u1", 200), ("u2", 400)):
            raw = json.dumps({"source": upload, "userId": user}).encode()
            self.assertEqual(self.probe(ok(said), raw=raw)[0], status)
        calls = self.probe(ok(said), source={**upload, "extra": "--exec"})[2]
        self.assertEqual(calls[0][2], {"source": upload, "grant": {upload["key"]: {"get": "x"}}})
        # One of several files: it may have no sound, and the answer says whether it has.
        raw = json.dumps({"source": upload, "silentOk": True}).encode()
        status, body, calls = self.probe(ok({**said, "sound": False, "hdr": True}), raw=raw)
        self.assertEqual((status, body["sound"], body["hdr"], calls[0][2]["silentOk"]), (200, False, True, True))
        raw = json.dumps({"source": LINK, "silentOk": True}).encode()
        self.assertNotIn("silentOk", self.probe(ok(said), raw=raw)[2][0][2])

    def test_why_a_video_cannot_be_had_is_a_422_and_anything_else_is_ours(self):
        for code in ("blocked", "private", "live_stream", "not_found"):
            self.assertEqual(self.probe(no(code))[:2], (422, {"code": code}))
        for result in (no("took_too_long"), no("crashed"), RuntimeError("lost")):
            self.assertEqual(self.probe(result)[:2], (503, {"code": "service_down"}))
        self.assertEqual(self.probe(no("bad_input"))[0], 400)
        # The API throws an upload away for a 422, so only the file's own fault is one.
        upload = {"type": "upload", "key": "u/u1/uploads/a1/talk.mp4"}
        self.assertEqual(self.probe(no("bad_file"), source=upload)[:2], (422, {"code": "bad_file"}))
        for code in ("not_found", "blocked", "service_down"):
            self.assertEqual(self.probe(no(code), source=upload)[0], 503, code)

    def test_nothing_is_looked_at_for_a_bad_request(self):
        self.assertEqual(self.probe(ok({}), authorization="Bearer x")[::2], (401, []))
        self.assertEqual(self.probe(ok({}), raw=b" " * (orchestrator.MOST_BODY + 1))[::2], (413, []))
        for raw in (b"nope", b"[]", b"{}", b'{"source":{"type":"file","url":"x"}}', b'{"source":{"type":"youtube","url":5}}', b'{"source":{"type":["youtube"]}}'):
            self.assertEqual(self.probe(ok({}), raw=raw)[::2], (400, []), raw)


class Cap(unittest.TestCase):
    def test_every_function_together_stays_under_the_global_cap(self):
        self.assertEqual(sizes.total_containers(), sizes.GLOBAL_MAX_CONTAINERS)

    def test_the_caps_are_the_plans_and_starter_unless_said(self):
        def renders(cap=None, faceless=None, plan=None):
            code = "import sizes; print(sizes.GLOBAL_MAX_CONTAINERS, sizes.SIZES['render'].containers, sizes.SIZES['segment'].containers, sizes.total_containers())"
            given = (("CLIPKIT_MAX_CONTAINERS", cap), ("CLIPKIT_FACELESS", faceless), ("CLIPKIT_MODAL_PLAN", plan))
            env = {key: value for key, value in os.environ.items() if key not in dict(given)}
            env.update({key: value for key, value in given if value})
            folder = os.path.dirname(sizes.__file__)
            return subprocess.run([sys.executable, "-B", "-c", code], cwd=folder, env=env, capture_output=True, text=True).stdout.split()

        # Not said: Starter's, which also run on Team.
        self.assertEqual(renders(), ["250", "70", "70", "250"])
        self.assertEqual(renders(plan="starter"), renders())
        self.assertEqual(renders(plan="team"), ["500", "188", "120", "500"])
        self.assertEqual(renders("400", plan="team"), ["400", "88", "120", "400"])
        # A video from an idea has containers of its own: the renders keep theirs.
        self.assertEqual(renders(faceless="1", plan="team"), ["500", "188", "120", "523"])
        self.assertEqual(renders("227", faceless="1"), ["227", "47", "70", "250"])
        # Never more than the plan has, never so few that nothing renders, and no plan that is not one.
        self.assertEqual(renders("400"), [])
        self.assertEqual(renders("20000", plan="team"), [])
        self.assertEqual(renders("50"), [])
        self.assertEqual(renders(plan="enterprise"), [])


if __name__ == "__main__":
    unittest.main()
