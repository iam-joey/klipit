import { useEffect, useRef, useState } from "react";
import type { About as AboutData, Licences as LicencesData, Problem, UpdateStatus } from "../bridge/types";
import { useBridge, useEngineEvents } from "../context";
import { percent } from "../lib/format";
import { isWeb } from "../lib/platform";
import { toProblem } from "../lib/problem";
import { Button, Card, ErrorNotice, PageHeader, ProgressBar, Setting } from "../ui";
import { Reveal } from "../ui/web";
import { SendReport } from "./SendReport";

/** Where the app's own update stands: asked once, then kept up to date by the engine's `update` events. */
export function useUpdate() {
  const bridge = useBridge();
  const [status, setStatus] = useState<UpdateStatus>({ state: "idle" });
  useEffect(() => {
    void bridge.updateStatus().then(setStatus, () => {});
  }, [bridge]);
  useEngineEvents((event) => {
    if (event.type === "update") setStatus(event.status);
  });
  return status;
}

/** Installs the update that is ready and starts the app again. Shown on every screen once an update is ready. */
export function UpdateBanner() {
  const bridge = useBridge();
  const status = useUpdate();
  const [problem, setProblem] = useState<Problem | null>(null);
  const [busy, setBusy] = useState(false);
  if (status.state !== "ready" || isWeb()) return null;
  async function install() {
    setBusy(true);
    try {
      await bridge.installUpdate();
    } catch (thrown) {
      setProblem(toProblem(thrown));
      setBusy(false);
    }
  }
  return (
    <div className="update-banner" role="status">
      <span>
        <strong>Version {status.version} is ready.</strong> The app restarts to update; anything being made carries on afterwards.
      </span>
      <Button variant="primary" busy={busy} onClick={() => void install()}>
        Restart to update
      </Button>
      {problem ? <ErrorNotice problem={problem} /> : null}
    </div>
  );
}

function updateLine(status: UpdateStatus): string {
  switch (status.state) {
    case "checking":
      return "Looking for a new version…";
    case "up_to_date":
      return "You have the latest version.";
    case "downloading":
      return `Downloading version ${status.version}${status.total ? ` (${percent(status.done, status.total)}%)` : ""}…`;
    case "ready":
      return `Version ${status.version} is ready to install.`;
    default:
      return "The app looks for updates by itself, a little after it opens and every few hours.";
  }
}

/** Settings → About: the version, updates, the licences page and the testers' stats. */
export function AboutCard({ onOpenLicences }: { onOpenLicences: () => void }) {
  const bridge = useBridge();
  const status = useUpdate();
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

  const checking = status.state === "checking" || status.state === "downloading";
  return (
    <Card>
      <h3 style={{ marginBottom: 10 }}>About</h3>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <Setting title={about ? `${about.name} ${about.version}` : "Version"} help={isWeb() ? "Update the server to update Clipkit." : updateLine(status)}>
        {isWeb() ? null : (
          <>
            {status.state === "downloading" && status.total ? <ProgressBar value={percent(status.done, status.total)} label="Downloading the update" /> : null}
            {status.state === "ready" ? (
              <Button variant="primary" onClick={() => void bridge.installUpdate().catch(fail)}>
                Restart to update
              </Button>
            ) : (
              <Button busy={checking} onClick={() => void bridge.checkForUpdate().catch(fail)}>
                Check for updates
              </Button>
            )}
          </>
        )}
      </Setting>
      {status.state === "failed" ? <ErrorNotice problem={status.problem} /> : null}
      <Setting title="Licences" help="Every program inside the app and the licence it comes under.">
        <Button onClick={onOpenLicences}>Licences…</Button>
      </Setting>
      <Setting title="Copy my stats" help="How long each step took and how many clips there were, for testers to paste in a message. Never a video's name or link, or any of its words.">
        <Button onClick={() => void copy("stats", bridge.statsText)}>{copied === "stats" ? "Copied" : "Copy my stats"}</Button>
      </Setting>
      <Setting title="Send report" help="Something went wrong? This saves one file on your Desktop with the recent log, your settings and how your last videos went, to send to the Clipkit team. Keys, what is said in your videos and your name are left out.">
        <SendReport variant="secondary" label="Send report…" />
      </Setting>
      {isWeb() ? null : (
        <Setting title="Logs" help="A plain-text log of what the app did and what went wrong, kept for a week on this Mac. Open the folder to look at it.">
          <Button onClick={() => void bridge.openLogsFolder().catch(fail)}>Open logs folder</Button>
        </Setting>
      )}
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
            {licences.texts_folder && !isWeb() ? (
              <div style={{ marginTop: 10 }}>
                <Reveal path={licences.texts_folder} label="Show the licence texts in Finder" onProblem={setProblem} />
              </div>
            ) : null}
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
