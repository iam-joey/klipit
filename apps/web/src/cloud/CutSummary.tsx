// On the page of a video "Edit my video" made: what was taken out of it, in one line, and the way to hear each cut and bring any back.

import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { paths } from "./paths";
import { useServices } from "./services";

export function CutSummary({ jobId }: { jobId: string }) {
  const { edits } = useServices();
  /** Undefined until it is known; null when there is nothing to say. */
  const [told, setTold] = useState<{ text: string; edited: boolean } | null | undefined>(undefined);
  useEffect(() => {
    let current = true;
    // (The video's document was kept when it was made: opening it costs nothing. Its reading is the editor's, fetched here and not with the first page.)
    // With no answer there is simply no line: the video is all there either way.
    if (edits)
      void Promise.all([edits.open(jobId, 1), import("./editor/cuts")]).then(
        ([edit, { cutSummary }]) => {
          if (current) setTold(Object.keys(edit.doc.cuts ?? {}).length ? { text: cutSummary(edit.doc), edited: edit.rev > 0 } : null);
        },
        () => {
          if (current) setTold(null);
        },
      );
    return () => {
      current = false;
    };
  }, [edits, jobId]);
  if (!edits || told === null) return null;
  // (Its place is held while it is worked out, so that the video below does not jump.)
  return (
    <div className="card row spread cut-told">
      <div>
        <strong>{told ? told.text : "Counting what was cut…"}</strong>
        {/* (A newer version is not always the person's doing: a default template makes one too. So it is not said that they changed anything.) */}
        {told?.edited ? <p className="muted small">If you changed the cuts in the editor, export there to get a video with them.</p> : null}
      </div>
      <Link className="btn" to={`${paths.edit(jobId, 1)}?view=cuts`} style={told ? undefined : { visibility: "hidden" }}>
        Check the cuts
      </Link>
    </div>
  );
}
