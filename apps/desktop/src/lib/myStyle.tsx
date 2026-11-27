import { useCallback, useEffect, useState } from "react";
import type { Problem, StyleChoice } from "../bridge/types";
import { useBridge } from "../context";
import { toProblem } from "./problem";

/**
 * The person's own style (the one new videos are made with), fetched once, with the way to stop using it. `onProblem` gets what goes wrong when stopping.
 * `setMine` is for the screen that saves one.
 */
export function useMyStyle(onProblem: (problem: Problem) => void): { mine: StyleChoice | null; setMine: (style: StyleChoice | null) => void; stop: () => void } {
  const bridge = useBridge();
  const [mine, setMine] = useState<StyleChoice | null>(null);
  useEffect(() => void bridge.myStyle().then(setMine, () => {}), [bridge]);
  const stop = useCallback(() => void bridge.clearMyStyle().then(() => setMine(null), (thrown) => onProblem(toProblem(thrown))), [bridge, onProblem]);
  return { mine, setMine, stop };
}

/** The "Stop using it" link that goes with a saved style. */
export function StopUsingIt({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className="link small" onClick={onClick}>
      Stop using it
    </button>
  );
}
