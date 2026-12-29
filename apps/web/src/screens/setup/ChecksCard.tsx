import { useCallback, useEffect, useState, type ReactNode } from "react";
import type { Health, MusicFolderStatus, Problem, ThisMac } from "../../bridge/types";
import { useBridge } from "../../context";
import { toProblem } from "../../lib/problem";
import { Badge, Button, Card, ErrorNotice, Tick, type TickState } from "../../ui";
import { musicEnabled } from "../../lib/flags";

/** The part of the first-launch checklist after the speech line and the thinking line: the app's own programs, the disk, the music folder and the server. */
export function ChecksCard({ onReady }: { onReady: (ok: boolean) => void }) {
  const bridge = useBridge();
  const [health, setHealth] = useState<Health | null>(null);
  const [music, setMusic] = useState<MusicFolderStatus | null>(null);
  const [mac, setMac] = useState<ThisMac | null>(null);
  const [checking, setChecking] = useState(true);
  const [problem, setProblem] = useState<Problem | null>(null);

  const check = useCallback(async () => {
    setChecking(true);
    setProblem(null);
    const fail = (thrown: unknown) => setProblem(toProblem(thrown));
    await Promise.all([bridge.healthCheck().then(setHealth, fail), bridge.musicFolderStatus().then(setMusic, fail), bridge.thisMac().then(setMac, fail)]);
    setChecking(false);
  }, [bridge]);
  useEffect(() => void check(), [check]);

  // A check that could not be made is not a reason to stop: only a program that did not start is.
  const broken = health?.tools.filter((tool) => !tool.ok) ?? [];
  useEffect(() => onReady(!checking && broken.length === 0), [checking, broken.length, onReady]);

  async function chooseMusicFolder() {
    try {
      const chosen = await bridge.chooseFolder(music?.folder ?? null);
      if (!chosen) return;
      await bridge.saveSettings({ ...(await bridge.getSettings()), music_folder: chosen });
      setMusic(await bridge.musicFolderStatus());
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  const disk = health?.disk;
  const tick = (state: TickState): TickState => (checking ? "working" : state);
  return (
    <Card>
      <div className="card-head">
        <div className="grow">
          <h2>Everything else</h2>
          <p className="muted small">Checked on the server. Only the app’s own programs have to be fine; the rest is a warning.</p>
        </div>
        {!checking ? (
          <Button variant="plain" onClick={() => void check()}>
            Check these again
          </Button>
        ) : null}
      </div>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <div>
        <Row
          tick={tick(health ? (broken.length === 0 ? "done" : "problem") : "todo")}
          title="The app’s own programs"
          note={health ? (broken.length === 0 ? "All of them start." : `${broken.map((tool) => tool.name).join(", ")} will not start. Part of the app is missing or damaged: download the app again and replace this copy.`) : "Checking…"}
        />
        <Row
          tick={tick(!disk || disk.free_gb === null ? "todo" : disk.low ? "problem" : "done")}
          title="Disk space"
          note={!disk ? "Checking…" : disk.free_gb === null ? "Could not tell how much room there is." : disk.low ? `Only ${disk.free_gb.toFixed(1)} GB is free. A long video needs about 10 GB while it is made: free some space.` : `${disk.free_gb.toFixed(0)} GB free.`}
        />
        {musicEnabled() ? (
          <Row
            tick={tick(music?.found && music.songs > 0 ? "done" : music?.folder ? "problem" : "todo")}
            title="My music folder"
            badge="Optional"
            note={musicNote(music)}
            action={
              <Button variant={music?.folder && music.found && music.songs > 0 ? "plain" : "secondary"} onClick={() => void chooseMusicFolder()}>
                {music?.folder ? "Change folder" : "Choose folder"}
              </Button>
            }
          />
        ) : null}
        <Row tick={tick(mac ? "done" : "todo")} title="This Mac" note={mac?.line ?? "Checking…"} />
      </div>
    </Card>
  );
}

function musicNote(music: MusicFolderStatus | null): string {
  if (!music) return "Checking…";
  if (!music.folder) return "No folder chosen, so clips have no music. Choose the folder your songs are in.";
  if (!music.found) return "This folder is not there. Plug the drive back in, or choose it again.";
  if (music.songs === 0) return "No songs found in it. Put sound files (m4a, mp3, wav) in the folder.";
  const moods = music.by_mood.filter(([, count]) => count > 0).map(([mood, count]) => `${mood} ${count}`).join(", ");
  return `${music.songs === 1 ? "1 song" : `${music.songs} songs`} found: ${moods}.`;
}

function Row({ tick, title, note, badge, action }: { tick: TickState; title: string; note: string; badge?: string; action?: ReactNode }) {
  return (
    <div className="check-row">
      <Tick state={tick} />
      <div className="grow stack" style={{ gap: 2 }}>
        <span className="row" style={{ gap: 8 }}>
          <strong>{title}</strong>
          {badge ? <Badge>{badge}</Badge> : null}
        </span>
        <span className="muted small">{note}</span>
      </div>
      {action}
    </div>
  );
}
