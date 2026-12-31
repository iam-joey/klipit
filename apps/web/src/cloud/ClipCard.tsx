import { useRef, useState } from "react";
import type { Clip } from "../bridge/cloudApi";
import { track } from "./analytics";
import { clipLength } from "./words";

/** One clip: the preview and the download. */
export function ClipCard({ clip, onStale }: { clip: Clip; onStale: () => void }) {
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
        <a className="btn" href={clip.downloadUrl} download onClick={() => track("clip_downloaded", { clip: clip.n })}>
          Download
        </a>
      </div>
    </li>
  );
}
