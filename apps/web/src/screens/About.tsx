import { useEffect, useRef, useState } from "react";
import type { About as AboutData, Licences as LicencesData, Problem } from "../bridge/types";
import { useBridge } from "../context";
import { toProblem } from "../lib/problem";
import { Button, Card, ErrorNotice, PageHeader, Setting } from "../ui";
import { SendReport } from "./SendReport";

/** Settings → About: the version, the licences page and the testers' stats. */
export function AboutCard({ onOpenLicences }: { onOpenLicences: () => void }) {
  const bridge = useBridge();
  const [about, setAbout] = useState<AboutData | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [copied, setCopied] = useState<"stats" | "logs" | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const fail = (thrown: unknown) => setProblem(toProblem(thrown));

  useEffect(() => {
    void bridge.about().then(setAbout, (thrown) => setProblem(toProblem(thrown)));
    return () => clearTimeout(copiedTimer.current);
  }, [bridge]);

  async function copy(what: "stats" | "logs", text: () => Promise<string>) {
    try {
      await bridge.copyText(await text());
      setProblem(null);
      setCopied(what);
      clearTimeout(copiedTimer.current);
      copiedTimer.current = setTimeout(() => setCopied(null), 2000);
    } catch (thrown) {
      fail(thrown);
    }
  }

  return (
    <Card>
      <h3 style={{ marginBottom: 10 }}>About</h3>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <Setting title={about ? `${about.name} ${about.version}` : "Version"} help="Update the server to update Clipkit." />
      <Setting title="Licences" help="Every program inside the app and the licence it comes under.">
        <Button onClick={onOpenLicences}>Licences…</Button>
      </Setting>
      <Setting title="Copy my stats" help="How long each step took and how many clips there were, for testers to paste in a message. Never a video's name or link, or any of its words.">
        <Button onClick={() => void copy("stats", bridge.statsText)}>{copied === "stats" ? "Copied" : "Copy my stats"}</Button>
      </Setting>
      <Setting title="Send report" help="Something went wrong? This makes one file you can download, with the recent log, your settings and how your last videos went, to send to the Clipkit team. Keys, what is said in your videos and your name are left out.">
        <SendReport variant="secondary" label="Send report…" />
      </Setting>
      <Setting title="Copy recent logs" help="The last 500 lines of the log, to paste in a message when something went wrong. Keys, tokens and the query part of links are taken out; never a video's words.">
        <Button onClick={() => void copy("logs", bridge.recentLogs)}>{copied === "logs" ? "Copied" : "Copy recent logs"}</Button>
      </Setting>
    </Card>
  );
}

/** Settings → About → Licences: every program inside the app, from THIRD_PARTY_NOTICES, and the app's version. */
export function Licences({ onBack }: { onBack: () => void }) {
  const bridge = useBridge();
  const [licences, setLicences] = useState<LicencesData | null>(null);
  const [about, setAbout] = useState<AboutData | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);

  useEffect(() => {
    const fail = (thrown: unknown) => setProblem(toProblem(thrown));
    void bridge.licences().then(setLicences, fail);
    void bridge.about().then(setAbout, fail);
  }, [bridge]);

  return (
    <div className="page">
      <div className="row spread">
        <PageHeader title="Licences">{about ? `${about.name} version ${about.version}` : null}</PageHeader>
        <Button variant="plain" onClick={onBack}>
          Back to Settings
        </Button>
      </div>
      {problem ? <ErrorNotice problem={problem} /> : null}
      {licences ? (
        <>
          <Card>
            <p className="muted">{licences.intro}</p>
          </Card>
          <Card>
            <ul className="licences">
              {licences.notices.map((notice) => (
                <li key={notice.name}>
                  <strong>{notice.name}</strong>
                  <div>{notice.licence ? `Licence: ${notice.licence}` : "Licence: see below"}</div>
                  {notice.details ? <pre className="muted small selectable">{notice.details}</pre> : null}
                </li>
              ))}
            </ul>
          </Card>
        </>
      ) : null}
    </div>
  );
}
