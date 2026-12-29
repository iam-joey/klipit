import { useEffect, useState } from "react";
import type { Problem } from "../../bridge/types";
import { useBridge, useDownloads, useSpeechSources } from "../../context";
import { approxSize } from "../../lib/format";
import { toProblem } from "../../lib/problem";
import { Button, Card, ErrorNotice, Tick } from "../../ui";
import { DownloadControls } from "../../ui/Download";

export const DEEPGRAM_SIGN_UP = "https://console.deepgram.com/signup";

/** Setup line 1: something that turns speech into words. Either a Deepgram key or the Whisper model, never both required. */
export function SpeechCard({ onReady }: { onReady: (ready: boolean) => void }) {
  const bridge = useBridge();
  const downloads = useDownloads();
  const { sources, refresh, problem: listProblem } = useSpeechSources();
  const [key, setKey] = useState("");
  const [checking, setChecking] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [replacing, setReplacing] = useState(false);

  const cloud = sources.find((source) => source.kind === "cloud");
  const local = sources.find((source) => source.kind === "local");
  const model = downloads.models?.find((candidate) => candidate.id === local?.id);
  const ready = sources.some((source) => source.ready);
  useEffect(() => onReady(ready), [ready, onReady]);

  async function saveKey() {
    setChecking(true);
    setProblem(null);
    try {
      await bridge.saveSpeechKey(cloud?.id ?? "deepgram", key);
      setKey("");
      setReplacing(false);
      await refresh();
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setChecking(false);
    }
  }

  async function removeKey() {
    await bridge.removeSpeechKey(cloud?.id ?? "deepgram").catch((thrown) => setProblem(toProblem(thrown)));
    await refresh();
  }

  const hasKey = cloud?.ready ?? false;
  const view = model ? downloads.view(model) : null;

  return (
    <Card>
      <div className="card-head">
        <Tick state={ready ? "done" : "todo"} />
        <div className="grow">
          <h2>Speech model</h2>
          <p className="muted small">Turns what is said in a video into words, so the best parts can be found.</p>
        </div>
      </div>
      <div className="card-body">
        <div className={`option ${hasKey ? "chosen" : ""}`}>
          <div className="option-title">
            <h3 className="grow">Add your Deepgram key</h3>
            {hasKey ? <span className="badge good">Key saved</span> : null}
          </div>
          <p className="muted">Fast: about a minute for a 2-hour video. New accounts get free credit. The audio is sent to Deepgram.</p>
          {hasKey && !replacing ? (
            <div className="row">
              <span className="muted small grow">The key is kept in the server’s encrypted secret store.</span>
              <Button variant="plain" onClick={() => setReplacing(true)}>
                Replace
              </Button>
              <Button variant="plain" onClick={removeKey}>
                Remove
              </Button>
            </div>
          ) : (
            <form
              className="row"
              onSubmit={(event) => {
                event.preventDefault();
                if (key.trim() && !checking) void saveKey();
              }}
            >
              <input className="field grow" type="password" placeholder="Paste your Deepgram key" aria-label="Deepgram key" autoComplete="off" spellCheck={false} value={key} onChange={(event) => setKey(event.target.value)} />
              <Button variant="primary" type="submit" busy={checking} disabled={!key.trim()}>
                {checking ? "Checking…" : "Save and check"}
              </Button>
            </form>
          )}
          {!hasKey || replacing ? (
            <button type="button" className="link small" style={{ alignSelf: "flex-start" }} onClick={() => void bridge.openUrl(DEEPGRAM_SIGN_UP)}>
              Get a Deepgram key
            </button>
          ) : null}
          {problem ?? listProblem ? <ErrorNotice problem={(problem ?? listProblem)!} /> : null}
        </div>

        <div className={`option ${local?.ready ? "chosen" : ""}`}>
          <div className="option-title">
            <h3 className="grow">Or download Whisper</h3>
            {local?.ready ? <span className="badge good">Downloaded</span> : null}
          </div>
          <p className="muted">
            {model ? capital(approxSize(model.approx_mb)) : "About 0.6 GB"}. Free and private: it runs on the server. About 17 minutes for a 2-hour video. Nothing downloads until you choose it.
          </p>
          {model && view ? <DownloadControls view={view} onStart={() => void downloads.start(model.id)} onPause={() => void downloads.pause(model.id)} startLabel="Download Whisper" /> : null}
          {downloads.problem ? <ErrorNotice problem={downloads.problem} /> : null}
        </div>
      </div>
    </Card>
  );
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
