import { useState } from "react";
import { APP_NAME } from "../lib/steps";
import { Button } from "../ui";
import { SpeechCard } from "./setup/SpeechCard";
import { ThinkingCard } from "./setup/ThinkingCard";

/** Shown once, at first launch: two lines, each of which gets a tick, then Continue. */
export function Setup({ onContinue }: { onContinue: () => void }) {
  const [speech, setSpeech] = useState(false);
  const [thinking, setThinking] = useState(false);
  const ready = speech && thinking;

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
          <h1>Welcome to {APP_NAME}</h1>
          <p className="muted">Two things to set up, then you’re ready. It takes a few minutes.</p>
        </header>
        <SpeechCard onReady={setSpeech} />
        <ThinkingCard onReady={setThinking} />
        <footer className="setup-footer">
          <span className={ready ? "badge good" : "muted small"} role="status">
            {ready ? "Ready" : "Both lines need a tick before you can continue."}
          </span>
          <Button variant="primary" large disabled={!ready} onClick={onContinue}>
            Continue
          </Button>
        </footer>
      </div>
    </div>
  );
}
