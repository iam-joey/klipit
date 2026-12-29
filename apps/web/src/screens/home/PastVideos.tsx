import { useState } from "react";
import type { VideoSummary } from "../../bridge/types";
import { useBridge } from "../../context";
import { listCost } from "../../lib/cost";
import { formatClock, plural, relativeDate } from "../../lib/results";
import { Badge, Button } from "../../ui";
import { DeleteVideoDialog } from "../DeleteVideoDialog";

const STATE = { working: "Making clips", ready: "", failed: "Stopped", cancelled: "Cancelled" } as const;

/** The videos made before. Clicking one opens its clips straight away, with no new transcript; Delete… takes one off the server (after asking). */
export function PastVideos({ videos, onOpen, onDeleted }: { videos: VideoSummary[]; onOpen: (key: string) => void; onDeleted: () => void }) {
  const bridge = useBridge();
  const [deleting, setDeleting] = useState<VideoSummary | null>(null);
  if (videos.length === 0) return <p className="muted">Videos you make clips from will be listed here.</p>;
  return (
    <div className="stack" style={{ gap: 8 }}>
      {videos.map((video) => (
        <div key={video.key} className="video-item">
          <button type="button" className="video-row" onClick={() => onOpen(video.key)}>
            {video.poster ? <img className="poster wide" src={bridge.assetUrl(video.poster)} alt="" /> : <span className="poster wide" />}
            <span className="grow stack" style={{ gap: 2 }}>
              <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{video.title}</strong>
              <span className="muted small">
                {formatClock(video.duration)} · {plural(video.clips, "clip")}
                {video.exported > 0 ? ` · ${video.exported} exported` : ""} · {relativeDate(video.updated_at)}
                {listCost(video.cost) ? ` · ${listCost(video.cost)}` : ""}
              </span>
            </span>
            {STATE[video.state] ? <Badge tone={video.state === "working" ? undefined : "warn"}>{STATE[video.state]}</Badge> : null}
          </button>
          <Button variant="danger" aria-label="Delete this video" title={`Delete “${video.title}” from the server`} onClick={() => setDeleting(video)}>
            Delete…
          </Button>
        </div>
      ))}
      {deleting ? (
        <DeleteVideoDialog
          videoKey={deleting.key}
          title={deleting.title}
          onClose={() => setDeleting(null)}
          onDeleted={() => {
            setDeleting(null);
            onDeleted();
          }}
        />
      ) : null}
    </div>
  );
}
