"""The runner, the local runner and (when the `modal` package is installed) the Modal fan-out, with a fake
`clipkit-step`."""

import contextlib
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import warnings
from unittest import mock

import common
import local
import orchestrator
import runner

FAKE = common.fake_step()


def setUpModule():
    os.environ["CLIPKIT_STEP_BIN"] = FAKE


def tearDownModule():
    os.environ.pop("CLIPKIT_STEP_BIN", None)
    os.unlink(FAKE)


def step(job_id, **more):
    return runner.run_step("fetch", {"job": common.job(job_id)}, **more)


@contextlib.contextmanager
def weighed(job_id, mb):
    """Runs the step `job_id` with the process it writes down weighed at `mb` in the process table: how much of a test's
    memory a busy machine keeps resident, and when it is looked at, are not the test's to say."""
    real = runner._processes
    with tempfile.TemporaryDirectory() as folder:
        note = os.path.join(folder, "pid")

        def processes():
            rows = real()
            if not os.path.exists(note):
                return rows
            with open(note) as file:
                heavy = int(file.read())
            if any(pid == heavy for pid, _, _ in rows):
                open(note + ".weighed", "w").close()
            return [(pid, parent, mb * 1024 if pid == heavy else rss) for pid, parent, rss in rows]

        with mock.patch.dict(os.environ, {"CLIPKIT_STEP_WORK": note}), mock.patch.object(runner, "_processes", processes):
            # The time is only so that a broken test ends.
            yield lambda **more: step(job_id, timeout=300, **more)


class Runner(unittest.TestCase):
    def test_an_answer_an_error_and_a_crash(self):
        self.assertTrue(step("j1")["ok"])
        self.assertEqual(step("error")["error"]["code"], "private")
        self.assertEqual(step("crash")["error"]["code"], "crashed")

    def test_the_cpu_and_memory_of_a_step_and_what_it_starts_are_measured(self):
        with weighed("busy", 700) as run:
            result = run()
        self.assertTrue(result["ok"])
        self.assertGreaterEqual(result["cpuSeconds"], 0.6)
        # What the step's child holds is counted with the step's own.
        self.assertGreaterEqual(result["peakMemoryMb"], 700)
        # A step that is stopped is paid for too.
        stopped = step("slow", timeout=1)
        self.assertGreaterEqual(stopped["seconds"], 1)
        self.assertIn("cpuSeconds", stopped)

    def test_the_process_table_says_what_each_holds(self):
        rows = {pid: (parent, kib) for pid, parent, kib in runner._processes()}
        self.assertEqual(rows[os.getpid()][0], os.getppid())
        self.assertGreater(rows[os.getpid()][1], 1024)

    def test_what_a_failed_or_stopped_link_step_took_through_the_proxy_is_seen(self):
        link = {"type": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}

        def ask(name, job_id, **more):
            return runner.run_step(name, {"job": common.job(job_id, source=link), "clip": 1}, **more)

        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(os.environ, {"CLIPKIT_YTDLP_PROXY": "http://proxy", "CLIPKIT_STEP_WORK": folder}):
            said = ask("fetch", "proxied-error")
            self.assertEqual((said["proxied"], said["usage"]), (True, [{"kind": "proxy", "units": 0.2}]))
            self.assertEqual(ask("fetch", "part", timeout=2)["proxyBytes"], 2000000)
            # A render's folder holds the job's sound from the store too: only its parts of the video count.
            self.assertEqual(ask("render", "part", timeout=2)["proxyBytes"], 1000000)
            # A step that uses no proxy says nothing of one.
            self.assertNotIn("proxyBytes", ask("finish", "error"))
        self.assertFalse(step("error")["proxied"])

    def test_a_job_the_api_switched_the_proxy_off_for_gets_none(self):
        link = {"type": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}
        job = common.job("proxied-error", source=link, proxy={"on": False, "usdPerGb": 4})
        with mock.patch.dict(os.environ, {"CLIPKIT_YTDLP_PROXY": "http://proxy"}):
            said = runner.run_step("fetch", {"job": job})
        self.assertFalse(said["proxied"])

    def test_a_step_over_its_memory_is_stopped(self):
        with weighed("hog", 300) as run:
            result = run(memory_limit_mb=200)
        self.assertEqual((result["oom"], result["error"]["code"]), (True, "out_of_memory"))

    def test_a_step_over_its_time_or_cancelled_is_stopped(self):
        self.assertEqual(step("slow", timeout=1)["error"]["code"], "took_too_long")
        stop = threading.Event()
        threading.Timer(0.5, stop.set).start()
        self.assertEqual(step("slow", stop=stop)["error"]["code"], "cancelled")

    def test_what_a_step_started_in_a_group_of_its_own_is_stopped_with_it(self):
        with tempfile.TemporaryDirectory() as folder:
            note = os.path.join(folder, "pid")
            with mock.patch.dict(os.environ, {"CLIPKIT_STEP_WORK": note}):
                self.assertEqual(step("child", timeout=2)["error"]["code"], "took_too_long")
            with open(note) as file:
                child = int(file.read())
        # Gone, or waiting to be collected.
        for _ in range(100):
            state = subprocess.run(["ps", "-o", "state=", "-p", str(child)], capture_output=True, text=True).stdout.strip()
            if state[:1] in ("", "Z"):
                return
            time.sleep(0.05)
        self.fail(f"the child is still running ({state})")

    def test_what_the_orchestrator_allows_a_run_shortens_its_time(self):
        began = time.monotonic()
        result = runner.run_step("render", {"job": common.job("slow"), "machineSeconds": 1}, timeout=20)
        self.assertEqual(result["error"]["code"], "took_too_long")
        self.assertLess(time.monotonic() - began, 10)

    def test_a_step_that_never_stops_talking_is_stopped(self):
        with mock.patch.object(runner, "MOST_OUTPUT", 100_000):
            result = step("flood", timeout=20)
        self.assertEqual((result["ok"], result["error"]["code"]), (False, "crashed"))


class Environment(unittest.TestCase):
    OURS = {
        "CLIPKIT_S3_SECRET_ACCESS_KEY": "bucket", "CLIPKIT_S3_ENDPOINT": "https://r2", "CLIPKIT_STORAGE": "s3",
        "CLIPKIT_CALLBACK_SECRET": "api", "MODAL_START_TOKEN": "api", "MODAL_TOKEN_SECRET": "api", "AWS_SECRET_ACCESS_KEY": "x",
        "CLIPKIT_DEEPGRAM_API_KEY": "speech", "OPENROUTER_API_KEY": "ai", "HTTPS_PROXY": "http://proxy", "SOMETHING_ELSE": "x",
        "CLIPKIT_YTDLP_PROXY": "http://user:pass@proxy",
        "CLIPKIT_VISION": "onnx", "PATH": "/usr/bin",
    }

    def given(self, step, link=True):
        env = runner.step_env(step, self.OURS, link)
        self.assertEqual(env.pop("CLIPKIT_MODE"), "cloud")
        return set(env)

    def test_each_step_gets_only_what_it_needs(self):
        plain = {"CLIPKIT_VISION", "PATH"}
        self.assertEqual(self.given("finish"), plain)
        for name in ("fetch", "probe", "render"):
            self.assertEqual(self.given(name), plain | {"CLIPKIT_YTDLP_PROXY"}, name)
            # An upload is opened with no proxy password about.
            self.assertEqual(self.given(name, link=False), plain, name)
        for name in ("transcript", "pick"):
            self.assertEqual(self.given(name), plain | {"CLIPKIT_DEEPGRAM_API_KEY", "OPENROUTER_API_KEY"}, name)
        for name in ("grant", "cache", "spent", "sweep"):
            self.assertEqual(self.given(name), plain | {"CLIPKIT_S3_SECRET_ACCESS_KEY", "CLIPKIT_S3_ENDPOINT", "CLIPKIT_STORAGE"}, name)

    def test_only_groq_deepgram_and_openrouter_keys_reach_a_step(self):
        others = {
            name: "operator's" for name in (
                "ANTHROPIC_API_KEY", "CLIPKIT_ANTHROPIC_API_KEY", "CLIPKIT_SECRET_ANTHROPIC", "GEMINI_API_KEY", "CLIPKIT_GEMINI_API_KEY",
                "CLIPKIT_SECRET_GEMINI", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CLIPKIT_TOKEN", "CLIPKIT_SECRETS_PASSPHRASE")
        }
        ours = {name: "ours" for name in ("GROQ_API_KEY", "CLIPKIT_GROQ_API_KEY", "CLIPKIT_SECRET_DEEPGRAM", "CLIPKIT_OPENROUTER_API_KEY")}
        switches = {name: "on" for name in ("CLIPKIT_OPENROUTER_ZDR", "CLIPKIT_DEEPGRAM_MIP_OPT_OUT", "CLIPKIT_JOB_MAX_USD")}
        stock = {"CLIPKIT_PEXELS_KEY": "stock", "CLIPKIT_PIXABAY_KEY": "stock"}
        for step in ("fetch", "probe", "transcript", "pick", "aiedit", "broll", "hooks", "render", "finish", "grant", "cache", "spent", "sweep"):
            given = set(runner.step_env(step, {**others, **ours, **switches, **stock})) - {"CLIPKIT_MODE"}
            wanted = set(ours) | set(switches) if step in ("transcript", "pick", "aiedit", "broll", "hooks") else set()
            self.assertEqual(given, wanted | set(stock) if step == "broll" else wanted, step)

    def test_the_steps_of_a_video_from_an_idea_get_their_keys_and_fake_switches(self):
        ours = {"OPENROUTER_API_KEY": "ai", "CLIPKIT_FAL_KEY": "fal", "FAL_KEY": "fal", "CLIPKIT_FAKE_VOICE": "1", "CLIPKIT_FAKE_PICTURES": "1"}
        fakes = {"CLIPKIT_FAKE_VOICE", "CLIPKIT_FAKE_PICTURES"}
        for step in ("script", "say", "voice", "pictures", "speak", "render", "fetch", "pick", "broll", "grant", "spent"):
            given = set(runner.step_env(step, ours)) - {"CLIPKIT_MODE"}
            wanted = set(fakes)
            if step in ("script", "say", "voice", "pictures", "pick", "broll"):
                wanted.add("OPENROUTER_API_KEY")
            if step == "pictures":
                wanted |= {"CLIPKIT_FAL_KEY", "FAL_KEY"}
            self.assertEqual(given, wanted, step)

    def test_the_step_that_is_started_sees_nothing_else(self):
        with mock.patch.dict(os.environ, self.OURS):
            seen = runner.run_step("render", {"job": common.job("env")}, env={"PATH": os.environ["PATH"]})["output"]["env"]
        self.assertEqual(seen["CLIPKIT_MODE"], "cloud")
        self.assertFalse([name for name in seen if name.startswith(("CLIPKIT_S3", "MODAL", "AWS")) or "SECRET" in name or "KEY" in name])


class Local(unittest.TestCase):
    def run_job(self, job_id, answer):
        receiver = common.Receiver(answer)
        self.addCleanup(receiver.close)
        outcome = local.run({**common.job(job_id), "callbackUrl": receiver.url}, local.LocalBackend(2), False)
        return outcome, receiver.events

    def test_a_whole_job_posts_its_events(self):
        outcome, events = self.run_job("j1", lambda event: (200, {"ok": True}))
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 3))
        self.assertEqual(events[-1]["type"], "done")
        self.assertTrue(all(event["jobId"] == "j1" and event["ts"] > 0 for event in events))

    def test_a_video_is_looked_at_before_there_is_a_job(self):
        import json

        def probe(source):
            return orchestrator.handle_probe("Bearer t", json.dumps({"source": source}).encode(), "t", local.LocalBackend(1))

        status, body = probe({"type": "upload", "key": "u/u1/uploads/a1/talk.mp4"})
        self.assertEqual((status, body), (200, {"durationSeconds": 600.0, "title": "A talk", "height": 1080}))
        self.assertEqual(probe({"type": "youtube", "url": "https://youtu.be/private"}), (422, {"code": "private"}))

    def test_clips_are_rendered_while_the_picking_goes_on(self):
        began = time.monotonic()
        seen = {}

        def note(event):
            seen.setdefault((event["type"], event.get("step")), time.monotonic() - began)
            return 200, {"ok": True}

        outcome, events = self.run_job("early", note)
        self.assertEqual((outcome["status"], outcome["clips"]), ("done", 3))
        self.assertLess(seen[("clip_ready", "render")], seen[("step_done", "pick")] - 1)
        self.assertEqual(sorted(e["clip"]["n"] for e in events if e["type"] == "clip_ready"), [1, 2, 3])

    def test_a_pick_that_dies_after_clips_leaves_them_and_ends_partial(self):
        outcome, events = self.run_job("early-dies", lambda event: (200, {"ok": True}))
        self.assertEqual(outcome["status"], "partial")
        self.assertEqual(sorted(e["clip"]["n"] for e in events if e["type"] == "clip_ready"), [1, 2])
        self.assertEqual((events[-1]["type"], events[-1]["error"]["code"]), ("failed", "partial"))

    def test_cancel_stops_a_pick_still_going(self):
        began = time.monotonic()
        outcome, events = self.run_job("early-cancel", lambda event: (200, {"ok": True, "cancel": event["type"] == "clip_ready"}))
        self.assertEqual(outcome["status"], "cancelled")
        self.assertEqual(events[-1]["type"], "failed")
        self.assertLess(time.monotonic() - began, 15)

    def test_cancel_stops_the_renders_still_going(self):
        began = time.monotonic()
        outcome, events = self.run_job("slow-renders", lambda event: (200, {"ok": True, "cancel": event["type"] == "clip_ready"}))
        self.assertEqual(outcome["status"], "cancelled")
        # Then only what the renders that were stopped cost.
        self.assertEqual([event["type"] for event in events[-2:]], ["clip_ready", "failed"])
        self.assertEqual({line["kind"] for line in events[-1]["usage"]}, {"compute"})
        self.assertLess(time.monotonic() - began, 15)


@unittest.skipUnless(importlib.util.find_spec("modal"), "the modal package is not installed")
class Modal(unittest.TestCase):
    def deployed(self, chosen):
        """What `app.py` deploys with `chosen` in the environment, read in a process of its own."""
        code = """
import json, warnings
warnings.simplefilter("ignore")
import app, sizes
specs = {name: function._spec_ for name, function in app.app.registered_functions.items()}
print(json.dumps({
    "secrets": {name: [repr(secret).split("'")[1] for secret in spec.secrets] for name, spec in specs.items()},
    "gpus": sorted(name for name, spec in specs.items() if spec.gpus),
    "steps": sorted(app.STEP_FUNCTIONS),
    "single": {name: app._on(name)["single_use_containers"] for name in sizes.SIZES},
    "restricted": app._on("render")["restrict_modal_access"],
    "chosen": app.CHOSEN,
}))
"""
        ours = ("CLIPKIT_FACELESS", "CLIPKIT_PROXY_SECRET")
        env = {**{name: value for name, value in os.environ.items() if name not in ours}, **chosen}
        folder = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        done = subprocess.run([sys.executable, "-B", "-c", code], cwd=folder, env=env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout.splitlines()[-1])

    def test_a_deployment_with_stand_in_speech_does_not_start(self):
        folder = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        env = {**os.environ, "CLIPKIT_FAKE_SPEECH": "1"}
        done = subprocess.run([sys.executable, "-B", "-c", "import app"], cwd=folder, env=env, capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("CLIPKIT_FAKE_SPEECH is set", done.stderr)

    def test_each_function_has_the_secrets_and_the_walls_it_should(self):
        import sizes

        found = self.deployed({"CLIPKIT_FACELESS": "1"})
        self.assertEqual(found["secrets"], {name: list(secrets) for name, secrets in sizes.SECRETS.items()})
        # What opens a stranger's file has no secret at all. Nor has the voice, which is our own model.
        self.assertEqual({name for name, secrets in found["secrets"].items() if not secrets}, {"fetch", "render", "finish", "fetch_big", "render_big", "segment", "probe_video", "speak"})
        self.assertEqual(found["gpus"], ["speak"])
        self.assertEqual({name for name, secrets in found["secrets"].items() if "clipkit-fal" in secrets}, {"pictures"})
        self.assertTrue(found["restricted"])
        self.assertEqual([found["single"][name] for name in ("fetch", "render_big", "segment", "finish", "script", "pictures", "speak")], [True, True, True, False, True, True, False])
        self.assertEqual(set(found["steps"]), set(sizes.SIZES))
        # A container reads the module again: the images carry what was chosen.
        self.assertEqual(found["chosen"], {"CLIPKIT_FACELESS": "1"})

    def test_without_videos_from_an_idea_nothing_of_theirs_is_deployed(self):
        import sizes

        found = self.deployed({})
        self.assertEqual(set(found["secrets"]), set(sizes.SECRETS) - set(sizes.FACELESS_FUNCTIONS))
        self.assertNotIn("clipkit-fal", [secret for secrets in found["secrets"].values() for secret in secrets])
        self.assertEqual((found["gpus"], found["chosen"]), ([], {}))
        self.assertEqual(set(found["steps"]), set(sizes.SIZES) - set(sizes.FACELESS_FUNCTIONS))
        # The proxy's secret is chosen the same way.
        proxied = self.deployed({"CLIPKIT_PROXY_SECRET": "clipkit-proxy"})
        self.assertEqual((proxied["secrets"]["render"], proxied["chosen"]), (["clipkit-proxy"], {"CLIPKIT_PROXY_SECRET": "clipkit-proxy"}))

    def test_start_job_takes_a_request_and_spawns_the_job(self):
        from fastapi.testclient import TestClient

        import app

        spawned = []

        async def spawn(*what):
            spawned.append(what)

        body = {**common.job(maxSeconds=100), "callbackUrl": "https://api.example.com/e"}
        seen = {}

        async def put(key, value, skip_if_exists=False):
            return seen.setdefault(key, value) is value

        secrets = {"MODAL_START_TOKEN": "tok", "CLIPKIT_CALLBACK_HOSTS": "api.example.com"}
        with mock.patch.dict(os.environ, secrets), mock.patch.object(app, "run_job") as run_job, mock.patch.object(app.modal.Dict, "from_name") as named:
            run_job.spawn.aio = spawn
            named.return_value.put.aio = put
            client = TestClient(app.start_job.local())
            self.assertEqual(client.post("/", json=body).status_code, 401)
            # Asked twice, started once.
            for _ in range(2):
                self.assertEqual(client.post("/", json=body, headers={"Authorization": "Bearer tok"}).status_code, 202)
        self.assertEqual([(job["jobId"], job["maxSeconds"], url) for job, url in spawned], [("j1", 100, "https://api.example.com/e")])

    def test_probe_answers_in_time_or_says_it_cannot(self):
        from fastapi.testclient import TestClient

        import app

        body = {"source": {"type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ"}}
        function = mock.Mock()
        function.remote = lambda step, payload: {"ok": True, "output": {"durationSeconds": 60.0, "title": "t"}}
        with mock.patch.dict(os.environ, {"MODAL_START_TOKEN": "tok"}), mock.patch.dict(app.STEP_FUNCTIONS, {"probe_video": function}):
            client = TestClient(app.probe.local())
            self.assertEqual(client.post("/", json=body).status_code, 401)
            answer = client.post("/", json=body, headers={"Authorization": "Bearer tok"})
            self.assertEqual((answer.status_code, answer.json()), (200, {"durationSeconds": 60.0, "title": "t"}))
            function.remote = lambda step, payload: time.sleep(1)
            with mock.patch.object(app, "PROBE_WAIT", 0.2):
                answer = client.post("/", json=body, headers={"Authorization": "Bearer tok"})
            self.assertEqual((answer.status_code, answer.json()), (503, {"code": "service_down"}))

    def test_a_step_that_modal_gave_up_on_is_still_paid_for(self):
        import app

        def stopped(step, payload):
            time.sleep(0.1)
            raise TimeoutError()

        function = mock.Mock()
        function.remote = stopped
        result = app.ModalBackend({"render": function}).run("render", "render", {})
        self.assertEqual(result["error"]["code"], "crashed")
        self.assertGreaterEqual(result["seconds"], 0.09)
        self.assertGreater(orchestrator.machine_usage("render", result)["costUsd"], 0)

    def test_closing_cancels_the_renders_that_have_not_finished(self):
        import app

        release, cancelled = threading.Event(), []

        class Call:
            def __init__(self, n):
                self.n = n

            def get(self):
                if self.n > 1:
                    release.wait(5)
                    raise TimeoutError()
                return {"ok": True, "output": {"n": self.n}, "seconds": 1.0}

            def cancel(self):
                cancelled.append(self.n)
                release.set()

        function = mock.Mock()
        function.spawn = lambda step, payload: Call(payload["clip"])
        running = app.ModalBackend({"render": function}).running()
        for n in (1, 2, 3):
            running.start(n, "render", "render", {"clip": n})
        self.assertEqual(running.next()[0], 1)
        ended = running.close()
        self.assertEqual(sorted(cancelled), [2, 3])
        # What Modal gave up on is still paid for.
        self.assertEqual({result["error"]["code"] for result in ended.values()}, {"crashed"})

    def test_a_pick_is_read_as_it_goes_and_cancelled_by_the_id_it_says(self):
        import app

        release, cancelled = threading.Event(), []

        def pick(step, payload):
            yield {"call": "fc-1"}
            yield {"told": {"n": 1}}
            release.wait(5)
            yield {"result": {"ok": True, "output": {}, "seconds": 1.0}}

        function = mock.Mock()
        function.remote_gen = pick
        call = mock.Mock()
        call.cancel = lambda: (cancelled.append(True), release.set())
        running = app.ModalBackend({"pick": function}).running()
        with mock.patch.object(app.modal.FunctionCall, "from_id", lambda name: call if name == "fc-1" else None):
            running.start("pick", "pick", "pick", {})
            self.assertEqual(running.next(), ("pick", {"n": 1}, None))
            running.close()
        self.assertEqual(cancelled, [True])

    def test_the_pick_function_says_its_id_the_clips_and_the_result_and_stops_its_step(self):
        import app

        stops = []

        def step(step, payload, **given):
            stops.append(given["stop"])
            given["told"]({"n": 1})
            if payload.get("slow"):
                given["stop"].wait(5)
            return {"ok": True}

        with mock.patch.object(app.runner, "run_step", step):
            said = list(app._stream("pick", "pick", {}))
            self.assertEqual([sorted(item) for item in said], [["call"], ["told"], ["result"]])
            cut_short = app._stream("pick", "pick", {"slow": True})
            next(cut_short), next(cut_short)
            cut_short.close()
        self.assertTrue(stops[-1].is_set())


if __name__ == "__main__":
    unittest.main()
