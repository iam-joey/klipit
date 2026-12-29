import { useState } from "react";
import type { Problem, ReportSent } from "../bridge/types";
import { useBridge } from "../context";
import { toProblem } from "../lib/problem";
import { Button, ErrorNotice } from "../ui";
import { Dialog } from "../ui/Dialog";
import { DownloadLink } from "../ui/web";

/** The name of the file, for the person to look for. */
const fileName = (path: string) => path.split("/").pop() ?? path;

/** "Send report": a button, and the box it opens. Used in Settings, on Setup and under every error. */
export function SendReport({ variant = "plain", label = "Send report" }: { variant?: "plain" | "secondary"; label?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant={variant} onClick={() => setOpen(true)}>
        {label}
      </Button>
      {open ? <ReportDialog onClose={() => setOpen(false)} /> : null}
    </>
  );
}

function ReportDialog({ onClose }: { onClose: () => void }) {
  const bridge = useBridge();
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [sent, setSent] = useState<ReportSent | null>(null);

  async function send() {
    setBusy(true);
    setProblem(null);
    try {
      setSent(await bridge.sendReport(note));
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setBusy(false);
    }
  }

  if (sent) {
    return (
      <Dialog title="Your report is ready" onClose={onClose}>
        <div className="stack">
          <p>
            {sent.how === "uploaded" ? "The report was sent." : <>Your report is ready: <strong className="selectable">{fileName(sent.path)}</strong>.</>}
          </p>
          {sent.how === "saved" ? <p><strong>Download it and send it to the Clipkit team.</strong></p> : null}
          <div className="row" style={{ justifyContent: "flex-end" }}>
            {sent.how === "saved" ? <DownloadLink path={sent.path} label="Download the report" /> : null}
            <Button variant="primary" onClick={onClose}>
              Done
            </Button>
          </div>
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog title="Send a report" onClose={onClose}>
      <div className="stack">
        <p className="muted">
          This makes one file with the app’s recent log, your settings and how your last videos went. It leaves out your keys, what is said in your videos, their names and links, and your name.
        </p>
        <label className="stack" style={{ gap: 6 }}>
          <strong>What went wrong? (optional)</strong>
          <textarea className="field" rows={4} aria-label="What went wrong" placeholder="For example: it stopped at “Writing down what is said”." value={note} maxLength={4000} onChange={(event) => setNote(event.target.value)} />
        </label>
        {problem ? <ErrorNotice problem={problem} /> : null}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <Button variant="plain" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" busy={busy} onClick={() => void send()}>
            Make report
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
