import { useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import type { Clip } from "../bridge/cloudApi";
import { track } from "./analytics";
import { paths } from "./paths";
import { useServices } from "./services";
import { clipLength } from "./words";

/** One clip: the preview and the download. */
export function ClipCard({ jobId, clip, editable, editLabel = "Edit", only, onStale, children }: { jobId: string; clip: Clip; editable: boolean; editLabel?: string; /** The job's one video: its download is what to press. */ only?: boolean; onStale: () => void; /** Under the card's buttons: posting. */ children?: ReactNode }) {
  const { edits } = useServices();
  // Every answer signs the links afresh. The player keeps its first one, or it would start over every 2 seconds.
  const [src, setSrc] = useState(clip.previewUrl);
  const asked = useRef(false);
  function failed() {
    if (clip.previewUrl !== src) setSrc(clip.previewUrl);
    else if (!asked.current) {
      asked.current = true;
      onStale();
    }
  }
  return (
    <li className="clip-card">
      <video src={src} poster={clip.thumbnailUrl ?? undefined} controls playsInline preload="metadata" aria-label={`Preview of ${clip.title}`} onError={failed} onLoadedData={() => (asked.current = false)} />
      <h3>{clip.title}</h3>
      <div className="row spread">
        <span className="muted small">{clipLength(clip.seconds)}</span>
        <span className="row">
          {edits && editable ? (
            <Link className="btn" to={paths.edit(jobId, clip.n)}>
              {editLabel}
            </Link>
          ) : null}
          <a className={only ? "btn primary large" : "btn"} href={clip.downloadUrl} download onClick={() => track("clip_downloaded", { clip: clip.n })}>
            Download
          </a>
        </span>
      </div>
      {children}
    </li>
  );
}
