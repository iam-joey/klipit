import type { Problem } from "../../bridge/types";
import { kindOf, type FindForm } from "../../lib/find";
import { StopUsingIt, useMyStyle } from "../../lib/myStyle";

/**
 * One plain line where a new video is started: the person's own style from Style Studio is used for new videos, with a way to stop. It says so when this
 * video will not get it (an edit style, layout or caption style was picked instead).
 */
export function MyStyleLine({ form, onProblem }: { form: FindForm; onProblem: (problem: Problem) => void }) {
  const { mine, stop } = useMyStyle(onProblem);
  if (!mine || kindOf(form) !== "podcast") return null;
  const overridden = form.editStyle !== null || form.layout !== "" || form.style !== "";
  return (
    <p className="small my-style-line">
      {overridden ? "Your own style from Style Studio is saved, but this video will not use it: you picked an edit style, layout or caption style below." : "New videos use your own style from Style Studio."}{" "}
      <StopUsingIt onClick={stop} />
    </p>
  );
}
