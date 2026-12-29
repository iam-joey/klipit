import { useEffect, useState } from "react";
import type { Freed, Problem } from "../bridge/types";
import { useBridge } from "../context";
import { formatBytes } from "../lib/format";
import { isCloud } from "../lib/cloud";
import { toProblem } from "../lib/problem";
import { Button, ErrorNotice } from "../ui";
import { Dialog } from "../ui/Dialog";

/**
 * Asks before a video is deleted, in plain words: what goes (the downloaded video, its clips and previews inside the app, and
 * how much room that frees) and what stays (what was already exported). The engine refuses a video that is still being worked
 * on; that comes back as the error shown here, with its "stop it first".
 */
export function DeleteVideoDialog({ videoKey, title, onClose, onDeleted }: { videoKey: string; title: string; onClose: () => void; onDeleted: (freed: Freed) => void }) {
  const bridge = useBridge();
  const [bytes, setBytes] = useState<number | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);

  useEffect(() => {
    void bridge.storageUsage().then((usage) => setBytes(usage.videos.find((video) => video.key === videoKey)?.bytes ?? null), () => {});
    void Promise.all([bridge.getSettings(), bridge.appInfo()]).then(([settings, info]) => setFolder(settings.export_folder ?? info.default_export_folder), () => {});
  }, [bridge, videoKey]);

  async function remove() {
    setBusy(true);
    setProblem(null);
    try {
      onDeleted(await bridge.deleteVideo(videoKey));
    } catch (thrown) {
      setProblem(toProblem(thrown));
      setBusy(false);
    }
  }

  return (
    <Dialog title="Delete this video?" onClose={busy ? () => {} : onClose}>
      <p>
        <strong>{title}</strong>
      </p>
      <p className="muted small">
        This removes the downloaded video, its clips and their previews from Clipkit{bytes !== null && bytes > 0 ? `, and frees about ${formatBytes(bytes)}` : ""}. You can’t undo it: to make clips from this video again, you would find them again from the start.
      </p>
      {isCloud() ? <p className="muted small">Clips you already downloaded are not touched.</p> : <p className="muted small selectable">Clips you already exported are not touched. They stay in {folder ?? "your export folder"}.</p>}
      {problem ? <ErrorNotice problem={problem} /> : null}
      <div className="dialog-actions">
        <Button onClick={onClose} disabled={busy}>
          Cancel
        </Button>
        <Button variant="danger" busy={busy} onClick={() => void remove()}>
          Delete video
        </Button>
      </div>
    </Dialog>
  );
}
