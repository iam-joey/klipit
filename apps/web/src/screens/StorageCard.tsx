import { useCallback, useEffect, useState } from "react";
import type { Freed, Problem, StorageUsage, VideoUse } from "../bridge/types";
import { useBridge } from "../context";
import { formatBytes } from "../lib/format";
import { isCloud } from "../lib/cloud";
import { toProblem } from "../lib/problem";
import { plural, relativeDate } from "../lib/results";
import { Button, Card, ErrorNotice, Setting } from "../ui";
import { Dialog } from "../ui/Dialog";
import { DeleteVideoDialog } from "./DeleteVideoDialog";

/** Videos not worked on for this many days are "old". */
export const OLD_AFTER_DAYS = 30;
/** Below this, freeing up is not worth offering: there is nothing big to give back. */
const WORTH_FREEING = 1_000_000;

/** What a removal gave back, in a sentence. */
export function freedText(freed: Freed, what: "deleted" | "freed"): string {
  const left = freed.skipped > 0 ? ` ${plural(freed.skipped, "video")} left alone because ${freed.skipped === 1 ? "it is" : "they are"} being made.` : "";
  if (what === "freed") return `${freed.bytes > 0 ? `Freed ${formatBytes(freed.bytes)}.` : "There was nothing big to free."}${left}`;
  return `${plural(freed.videos, "video")} deleted${freed.bytes > 0 ? `, ${formatBytes(freed.bytes)} freed` : ""}.${left}`;
}

/**
 * Settings → Storage: how much room Clipkit takes on this server and which videos take it, the biggest first. Each video can be
 * deleted, or have only its big downloaded picture freed (its clips stay and can still be played). Videos not worked on for a month
 * can all be deleted at once. Whatever was already exported is never touched.
 */
export function StorageCard() {
  const bridge = useBridge();
  const [usage, setUsage] = useState<StorageUsage | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<VideoUse | null>(null);
  const [pruning, setPruning] = useState(false);

  const load = useCallback(() => bridge.storageUsage().then(setUsage, (thrown) => setProblem(toProblem(thrown))), [bridge]);
  useEffect(() => void load(), [load]);

  async function freeUp(video: VideoUse) {
    setWorking(video.key);
    setProblem(null);
    setNote(null);
    try {
      setNote(`${video.title}: ${freedText(await bridge.freeUpVideo(video.key), "freed")}`);
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setWorking(null);
      void load();
    }
  }

  const done = (freed: Freed) => {
    setDeleting(null);
    setPruning(false);
    setProblem(null);
    setNote(freedText(freed, "deleted"));
    void load();
  };

  const cutoff = Date.now() / 1000 - OLD_AFTER_DAYS * 86400;
  const old = usage?.videos.filter((video) => video.updated_at < cutoff) ?? [];
  const oldBytes = old.reduce((sum, video) => sum + video.bytes, 0);

  return (
    <Card>
      <h3 style={{ marginBottom: 10 }}>Storage</h3>
      {usage ? (
        <p className="muted small" style={{ marginBottom: 10 }}>
          Clipkit uses {formatBytes(usage.total_bytes)} {isCloud() ? "in your account" : "on this server"}, {formatBytes(usage.videos_bytes)} of it for videos. Deleting a video never touches the clips you already exported.
        </p>
      ) : null}
      {problem ? <ErrorNotice problem={problem} /> : null}
      {note ? (
        <p className="muted small" role="status" style={{ marginBottom: 10 }}>
          {note}
        </p>
      ) : null}
      {usage && usage.videos.length === 0 ? <p className="muted small">No videos are kept yet.</p> : null}
      {usage?.videos.map((video) => (
        <Setting key={video.key} title={video.title} help={`${formatBytes(video.bytes)} · ${relativeDate(video.updated_at)} · ${plural(video.clips, "clip")}`}>
          {video.freeable_bytes >= WORTH_FREEING ? (
            <Button busy={working === video.key} onClick={() => void freeUp(video)} title={`Removes the downloaded video (${formatBytes(video.freeable_bytes)}) and keeps the clips, which can still be played. It is downloaded again if you edit or export.`}>
              Free up space
            </Button>
          ) : null}
          <Button variant="danger" disabled={working === video.key} aria-label={`Delete ${video.title}`} onClick={() => setDeleting(video)}>
            Delete…
          </Button>
        </Setting>
      ))}
      {usage && usage.videos.length > 0 ? (
        <div className="row spread" style={{ marginTop: 14 }}>
          <span className="muted small">{old.length > 0 ? `${plural(old.length, "video")} not worked on for ${OLD_AFTER_DAYS} days (${formatBytes(oldBytes)}).` : `No video is older than ${OLD_AFTER_DAYS} days.`}</span>
          <Button variant="danger" disabled={old.length === 0} onClick={() => setPruning(true)}>
            Delete all videos older than {OLD_AFTER_DAYS} days…
          </Button>
        </div>
      ) : null}

      {deleting ? <DeleteVideoDialog videoKey={deleting.key} title={deleting.title} onClose={() => setDeleting(null)} onDeleted={done} /> : null}
      {pruning ? <PruneDialog videos={old} bytes={oldBytes} onClose={() => setPruning(false)} onDone={done} /> : null}
    </Card>
  );
}

/** Asks before every old video is deleted, saying how many, how much room that frees, and what stays. */
function PruneDialog({ videos, bytes, onClose, onDone }: { videos: VideoUse[]; bytes: number; onClose: () => void; onDone: (freed: Freed) => void }) {
  const bridge = useBridge();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);

  async function remove() {
    setBusy(true);
    setProblem(null);
    try {
      onDone(await bridge.deleteOldVideos(OLD_AFTER_DAYS));
    } catch (thrown) {
      setProblem(toProblem(thrown));
      setBusy(false);
    }
  }

  return (
    <Dialog title={`Delete videos older than ${OLD_AFTER_DAYS} days?`} onClose={busy ? () => {} : onClose}>
      <p className="muted small">
        {plural(videos.length, "video")} that {videos.length === 1 ? "has" : "have"} not been worked on for more than {OLD_AFTER_DAYS} days will be removed from Clipkit, with {videos.length === 1 ? "its" : "their"} downloaded video, clips and previews. That frees about {formatBytes(bytes)}. You can’t undo it. Clips you already exported are not touched.
      </p>
      <ul className="muted small" style={{ margin: 0, paddingLeft: 18 }}>
        {videos.slice(0, 5).map((video) => (
          <li key={video.key}>{video.title}</li>
        ))}
        {videos.length > 5 ? <li>and {videos.length - 5} more</li> : null}
      </ul>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <div className="dialog-actions">
        <Button onClick={onClose} disabled={busy}>
          Cancel
        </Button>
        <Button variant="danger" busy={busy} onClick={() => void remove()}>
          Delete {plural(videos.length, "video")}
        </Button>
      </div>
    </Dialog>
  );
}
