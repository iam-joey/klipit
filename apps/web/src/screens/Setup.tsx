import { useState } from "react";
import { APP_NAME } from "../lib/steps";
import { Button } from "../ui";
import { SendReport } from "./SendReport";
import { ChecksCard } from "./setup/ChecksCard";
import { SpeechCard } from "./setup/SpeechCard";
import { ThinkingCard } from "./setup/ThinkingCard";

/** Why the checklist is on screen: the first launch, something it needs is missing, or the person opened it from Settings. */
export type Intro = "welcome" | "missing" | "check";

const HEADINGS: Record<Intro, [string, string]> = {
  welcome: [`Welcome to ${APP_NAME}`, "Two things to set up, then you’re ready. It takes a few minutes."],
  missing: ["One thing needs fixing", `${APP_NAME} cannot make clips until the line below that has no tick is put right.`],
  check: ["Checklist", `Everything ${APP_NAME} needs, checked just now.`],
};

/**
 * The checklist: shown at first launch, again whenever something it needs is missing, and any time from Settings. A speech line, a
 * thinking line and the app's own programs each need a tick before Continue; the disk and the music folder only warn.
 */
export function Setup({ onContinue, intro = "welcome" }: { onContinue: () => void; intro?: Intro }) {
  const [speech, setSpeech] = useState(false);
  const [thinking, setThinking] = useState(false);
  const [checks, setChecks] = useState(false);
  const ready = speech && thinking && checks;

  return (
    <div className="main">
      <div className="setup">
        <header className="page-header">
          <div className="hero-mark" aria-hidden>
            <svg width="30" height="30" viewBox="0 0 30 30">
              <rect x="8" y="3" width="14" height="24" rx="3" fill="#fff" />
              <path d="M13 11l6 4-6 4z" fill="#6e5bff" />
            </svg>
          </div>
          <h1>{HEADINGS[intro][0]}</h1>
          <p className="muted">{HEADINGS[intro][1]}</p>
        </header>
        <SpeechCard onReady={setSpeech} />
        <ThinkingCard onReady={setThinking} />
        <ChecksCard onReady={setChecks} />
        <footer className="setup-footer">
          <span className={ready ? "badge good" : "muted small"} role="status">
            {ready ? "Ready" : "The speech line, the thinking line and the app’s programs need a tick before you can continue."}
          </span>
          <span className="row">
            <SendReport label="Having trouble? Send report" />
            <Button variant="primary" large disabled={!ready} onClick={onContinue}>
              Continue
            </Button>
          </span>
        </footer>
      </div>
    </div>
  );
}
