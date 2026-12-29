import type { Problem } from "../bridge/types";
import { useOpenSetup } from "../context";
import { fixesFor, reportable, setupLabel } from "../lib/fixes";
import { Button, ErrorNotice } from "../ui";
import { SendReport } from "./SendReport";

/**
 * A problem in the engine's words, with the buttons that put it right (see `fixesFor`) and, always, "Send report". `onRetry` is what
 * "Try again" does where the screen knows how to start the same thing again; without it the button is not shown.
 */
export function ProblemPanel({ problem, onRetry }: { problem: Problem; onRetry?: () => void }) {
  const openSetup = useOpenSetup();
  const fixes = fixesFor(problem);
  const retry = fixes.includes("retry") && onRetry;
  const setup = fixes.includes("setup") && openSetup;

  return (
    <div className="stack" style={{ gap: 8 }}>
      <ErrorNotice problem={problem} />
      {fixes.includes("sign_in") ? <p className="muted small">Sign in to it in a terminal on the machine the server runs on, then press Try again.</p> : null}
      <div className="row">
        {setup ? (
          <Button variant="primary" onClick={setup}>
            {setupLabel(problem)}
          </Button>
        ) : null}
        {retry ? (
          <Button variant={fixes.includes("sign_in") || setup ? "secondary" : "primary"} onClick={onRetry}>
            Try again
          </Button>
        ) : null}
        {reportable(problem) ? <SendReport /> : null}
      </div>
    </div>
  );
}
