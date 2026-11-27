import { useEffect, useState } from "react";
import type { Problem, StyleChoice } from "../../bridge/types";
import { useBridge } from "../../context";
import type { FindForm } from "../../lib/find";
import { toProblem } from "../../lib/problem";

/**
 * One plain line where a new video is started: the person's own style from Style Studio is used for new videos, with a way to stop. It says so when this
 * video will not get it (an edit style, layout or caption style was picked instead).
 */
export function MyStyleLine({ form, onProblem }: { form: FindForm; onProblem: (problem: Problem) => void }) {
  const bridge = useBridge();
  const [mine, setMine] = useState<StyleChoice | null>(null);
  useEffect(() => void bridge.myStyle().then(setMine, () => {}), [bridge]);
  if (!mine || form.contentType !== "podcast") return null;
  const overridden = form.editStyle !== "mix" || form.layout !== "" || form.style !== "";
  return (
    <p className="small my-style-line">
      {overridden ? "Your own style from Style Studio is saved, but this video will not use it: you picked an edit style, layout or caption style below." : "New videos use your own style from Style Studio."}{" "}
      <button type="button" className="link small" onClick={() => void bridge.clearMyStyle().then(() => setMine(null), (thrown) => onProblem(toProblem(thrown)))}>
        Stop using it
      </button>
    </p>
  );
}
