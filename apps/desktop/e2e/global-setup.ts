import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const TOKEN = process.env.E2E_TOKEN ?? "e2e-token";
export const BASE = `http://127.0.0.1:${process.env.E2E_PORT ?? "47861"}`;
export const VIDEO = join(tmpdir(), "ckweb-fixtures", "talk.mp4");

/** A short test video made by ffmpeg: a moving test picture and a tone, 90 seconds (the fake speech fills it with words). */
function makeVideo() {
  if (existsSync(VIDEO)) return;
  mkdirSync(join(tmpdir(), "ckweb-fixtures"), { recursive: true });
  const made = spawnSync(
    "ffmpeg",
    ["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=90", "-f", "lavfi", "-i", "sine=frequency=330:duration=90", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", VIDEO],
    { stdio: "inherit" },
  );
  if (made.status !== 0) throw new Error("ffmpeg could not make the test video");
}

/** A command of the server, as the page asks it. */
export async function api<T = unknown>(command: string, args: Record<string, unknown> = {}, base = BASE): Promise<T> {
  const response = await fetch(`${base}/api/cmd/${command}`, { method: "POST", headers: { "Content-Type": "application/json", Authorization: `Bearer ${TOKEN}` }, body: JSON.stringify(args) });
  const text = await response.text();
  if (!response.ok) throw new Error(`${command}: HTTP ${response.status} ${text}`);
  return (text ? JSON.parse(text) : null) as T;
}

export default async function globalSetup() {
  makeVideo();
  // Past the first-run checklist, as a person who finished it would be, and with exports inside the test's own home folder
  // (never the real Movies folder).
  const settings = await api<Record<string, unknown>>("get_settings");
  const info = await api<{ home: string }>("app_info");
  await api("save_settings", { settings: { ...settings, setup_done: true, export_folder: `${info.home}/exports` } });
}
