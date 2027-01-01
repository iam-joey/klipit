import { useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import type { Clip } from "../bridge/cloudApi";
import { track } from "./analytics";
import { paths } from "./paths";
import { useServices } from "./services";
import { clipLength } from "./words";

/** Saves every clip, one after another: each link is an attachment, so the page stays. */
export async function downloadAll(clips: Clip[]): Promise<void> {
  for (const [at, clip] of clips.entries()) {
    // (Pressed all at once, a browser takes only the last.)
    if (at) await new Promise((done) => setTimeout(done, DOWNLOAD_GAP_MS));
    const link = document.createElement("a");
    link.href = clip.downloadUrl;
    link.download = "";
    document.body.append(link);
    link.click();
    link.remove();
    track("clip_downloaded", { clip: clip.n });
  }
}
const DOWNLOAD_GAP_MS = 600;

/** One clip: the preview, how long it is, why it was picked, and what can be done with it. */
export function ClipCard({ jobId, clip, editable, editLabel = "Edit", only, onStale, children }: { jobId: string; clip: Clip; editable: boolean; editLabel?: string; /** The job's one video: its download is what to press. */ only?: boolean; onStale: () => void; /** Under the card's buttons: posting. */ children?: ReactNode }) {
  const { edits } = useServices();
  // Every answer signs the links afresh. The player keeps its first one, or it would start over every 2 seconds.
  const [src, setSrc] = useState(clip.previewUrl);
  const asked = useRef(false);
  // A video is taken to be tall until it says it is wide.
  const [wide, setWide] = useState(false);
  function failed() {
    if (clip.previewUrl !== src) setSrc(clip.previewUrl);
    else if (!asked.current) {
      asked.current = true;
      onStale();
    }
  }
  return (
    <li className={wide ? "clip-card wide" : "clip-card"}>
      <video src={src} poster={clip.thumbnailUrl ?? undefined} controls playsInline preload="metadata" aria-label={`Preview of ${clip.title}`} onError={failed} onLoadedData={() => (asked.current = false)} onLoadedMetadata={(event) => setWide(event.currentTarget.videoWidth > event.currentTarget.videoHeight)} />
      <h3>{clip.title}</h3>
      <p className="muted small clip-why">
        <span className="clip-length">{clipLength(clip.seconds)}</span>
        {clip.reason ? ` · ${clip.reason}` : null}
      </p>
      <div className="clip-actions">
        <a className={only ? "btn primary large" : "btn primary"} href={clip.downloadUrl} download onClick={() => track("clip_downloaded", { clip: clip.n })}>
          Download
        </a>
        {edits && editable ? (
          <Link className="btn" to={paths.edit(jobId, clip.n)}>
            {editLabel}
          </Link>
        ) : null}
        {children}
      </div>
    </li>
  );
}
