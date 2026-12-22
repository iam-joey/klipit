import { spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { api, chooseVideoAndFind, expect, test, VIDEO, waitForClips } from "./fixtures";
import { TOKEN } from "./global-setup";

test("reloading the page in the middle of a job picks the progress up again and the job finishes", async ({ signedIn: page, streams }) => {
  await chooseVideoAndFind(page);
  await expect(page.getByText("Finding your clips")).toBeVisible();
  // A step is running, so the page is reloaded with the job half done.
  await expect(page.getByRole("progressbar").first()).toBeVisible();
  const before = streams.length;
  await page.reload();
  // The Results screen of the running job is back (not Home with an empty form) and says where the job is.
  await expect(page.getByText("Finding your clips")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("button", { name: "Cancel" })).toBeVisible();
  expect(streams.length).toBeGreaterThan(before);
  // And the events keep coming: the job goes on to the end through the new stream.
  await waitForClips(page);
  await expect(page.getByText("Finding your clips")).toHaveCount(0);
});

test("the page finds its server again after the server is stopped and started, and the events flow again", async ({ page, faults }) => {
  // While the server is down every request is refused; that is the test, not a fault.
  faults.allow(/ERR_CONNECTION_REFUSED|ERR_CONNECTION_RESET|ERR_EMPTY_RESPONSE|ERR_INCOMPLETE_CHUNKED_ENCODING|ERR_NETWORK/, /Failed to load resource/);
  // A second server of its own (its own port and home), so that this one can be stopped without touching the suite's.
  const info = JSON.parse(readFileSync(join(tmpdir(), "ckweb-server.json"), "utf8")) as { binary: string; ui: string; env: Record<string, string> };
  const port = String(Number(process.env.E2E_PORT ?? "47861") + 1);
  const base = `http://127.0.0.1:${port}`;
  const home = mkdtempSync(join(tmpdir(), "ckweb-e2e-second-"));
  let server: ChildProcess | null = null;
  const start = async () => {
    server = spawn(info.binary, ["--port", port, "--ui", info.ui], { stdio: "ignore", env: { ...process.env, ...info.env, CLIPKIT_HOME: home } });
    await expect.poll(() => fetch(`${base}/api/health`, { headers: { Authorization: `Bearer ${TOKEN}` } }).then((response) => response.status, () => 0), { timeout: 30_000 }).toBe(200);
  };
  try {
    await start();
    const settings = await api<Record<string, unknown>>("get_settings", {}, base);
    await api("save_settings", { settings: { ...settings, setup_done: true } }, base);
    const streams: string[] = [];
    page.on("request", (request) => request.url().includes("/api/events") && streams.push(request.url()));
    await page.goto(`${base}/?token=${TOKEN}`);
    await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
    await expect.poll(() => streams.length).toBeGreaterThan(0);
    const before = streams.length;

    // Stopped hard (as a crash or a kill is), then started again on the same folder and port.
    (server as ChildProcess | null)?.kill("SIGKILL");
    await new Promise((resolve) => setTimeout(resolve, 3000));
    await start();
    await expect.poll(() => streams.length, { timeout: 60_000 }).toBeGreaterThan(before);

    // The page hears the new server: a job started from elsewhere shows up on Home without a reload.
    const uploaded = await fetch(`${base}/api/upload`, { method: "POST", headers: { Authorization: `Bearer ${TOKEN}` }, body: (() => { const form = new FormData(); form.append("file", new Blob([readFileSync(VIDEO)]), "again.mp4"); return form; })() });
    const { path } = (await uploaded.json()) as { path: string };
    const options = { input: path, content_type: "auto", count: "auto", length: null, lengths: "both", edit_style: null, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto", sounds_on: false, sounds_volume: 1, swears: "show" };
    await api("find_clips", { options }, base);
    await expect(page.getByText("Finding your clips").or(page.getByText(/again/)).first()).toBeVisible({ timeout: 30_000 });
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  } finally {
    (server as ChildProcess | null)?.kill("SIGKILL");
    rmSync(home, { recursive: true, force: true });
  }
});
