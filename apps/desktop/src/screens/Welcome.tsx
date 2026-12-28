import { useState } from "react";
import type { ContentType } from "../bridge/types";
import { APP_NAME } from "../lib/steps";
import { defaultKind, setDefaultKind } from "../lib/welcome";
import { Button, Card } from "../ui";
import { InstagramCard } from "./InstagramCard";

const KINDS: [ContentType | null, string, string][] = [
  ["podcast", "Podcasts", "Conversations, interviews and talks."],
  ["gaming", "Gaming", "Gameplay with a facecam, streams and highlights."],
  [null, "Not sure yet", `${APP_NAME} will tell by itself for each video.`],
];

/** The short welcome after making a Cloud account: what you make (which Home starts on), and Instagram if you like. Nothing here is needed. */
export function CloudWelcome({ onContinue }: { onContinue: () => void }) {
  const [kind, setKind] = useState<ContentType | null>(defaultKind);
  const choose = (next: ContentType | null) => {
    setKind(next);
    setDefaultKind(next);
  };
  return (
    <div className="main">
      <div className="setup">
        <header className="page-header">
          <h1>Welcome to {APP_NAME}</h1>
          <p className="muted">Two quick questions, both optional. You can change them later.</p>
        </header>
        <Card>
          <div className="stack">
            <h2>What do you make?</h2>
            <div className="segmented" role="group" aria-label="What you make">
              {KINDS.map(([id, label]) => (
                <button key={label} type="button" aria-pressed={kind === id} onClick={() => choose(id)}>
                  {label}
                </button>
              ))}
            </div>
            <p className="muted small">{KINDS.find(([id]) => id === kind)?.[2]}</p>
          </div>
        </Card>
        <InstagramCard />
        <footer className="setup-footer">
          <span className="muted small">You can connect Instagram any time in Settings.</span>
          <Button variant="primary" large onClick={onContinue}>
            Start making clips
          </Button>
        </footer>
      </div>
    </div>
  );
}
