import { useState } from "react";
import type { Problem } from "../bridge/types";
import { useBridge, useOpenSetup } from "../context";
import { fixesFor, reportable, setupLabel } from "../lib/fixes";
import { toProblem } from "../lib/problem";
import { Button, ErrorNotice } from "../ui";
import { SendReport } from "./SendReport";

/**
 * A problem in the engine's words, with the buttons that put it right (see `fixesFor`) and, always, "Send report". `onRetry` is what
 * "Try again" does where the screen knows how to start the same thing again; without it the button is not shown.
 */
export function ProblemPanel({ problem, onRetry }: { problem: Problem; onRetry?: () => void }) {
  const bridge = useBridge();
  const openSetup = useOpenSetup();
  const [signIn, setSignIn] = useState<"idle" | "opened" | Problem>("idle");
  const fixes = fixesFor(problem);
  const retry = fixes.includes("retry") && onRetry;
  const setup = fixes.includes("setup") && openSetup;

  async function openSignIn() {
    try {
      await bridge.openSignIn(problem.subject ?? "claude");
      setSignIn("opened");
    } catch (thrown) {
      setSignIn(toProblem(thrown));
    }
  }

  return (
    <div className="stack" style={{ gap: 8 }}>
      <ErrorNotice problem={problem} />
      {typeof signIn === "object" ? <ErrorNotice problem={signIn} /> : null}
      {signIn === "opened" ? <p className="muted small" role="status">Finish signing in in the window that opened, then press Try again.</p> : null}
      <div className="row">
        {fixes.includes("sign_in") ? (
          <Button variant="primary" onClick={() => void openSignIn()}>
            Sign in
          </Button>
        ) : null}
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
