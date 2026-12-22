import { useCallback, useEffect, useRef, useState } from "react";
import type { ApiPreset, Problem, Thinking, ThinkingOption } from "../../bridge/types";
import { useBridge } from "../../context";
import { isWeb } from "../../lib/platform";
import { toProblem } from "../../lib/problem";
import { CHOICE_TITLES, stepsFor, text, type Choice, type Step } from "../../lib/steps";
import { Badge, Button, Card, DetailsToggle, ErrorNotice, Tick, type TickState } from "../../ui";

/** Setup line 2: a thinking model that picks the clips: Claude Code, else Codex, else an API key. */
export function ThinkingCard({ onReady }: { onReady: (ready: boolean) => void }) {
  const bridge = useBridge();
  const [thinking, setThinking] = useState<Thinking | null>(null);
  const [checking, setChecking] = useState(true);
  const [problem, setProblem] = useState<Problem | null>(null);
  const latest = useRef(0);

  const check = useCallback(async () => {
    const turn = ++latest.current;
    setChecking(true);
    setProblem(null);
    try {
      const found = await bridge.checkThinking(true);
      if (turn === latest.current) setThinking(found);
    } catch (thrown) {
      if (turn === latest.current) setProblem(toProblem(thrown));
    } finally {
      if (turn === latest.current) setChecking(false);
    }
  }, [bridge]);

  useEffect(() => void check(), [check]);

  const ready = thinking?.using != null;
  useEffect(() => onReady(ready), [ready, onReady]);

  const used = thinking?.options.find((option) => option.id === thinking.using);
  const fixing = thinking?.options.find((option) => option.id === thinking.fix);
  const tick: TickState = checking ? "working" : ready ? "done" : thinking || problem ? "problem" : "todo";

  return (
    <Card>
      <div className="card-head">
        <Tick state={tick} />
        <div className="grow">
          <h2>Thinking model</h2>
          <p className="muted small">The model you already pay for. It reads the transcript and picks the clips.</p>
        </div>
        {ready && !checking ? (
          <Button variant="plain" onClick={() => void check()}>
            Check again
          </Button>
        ) : null}
      </div>
      <div className="card-body">
        {checking && !ready ? (
          <p className="muted">{isWeb() ? "Checking for a thinking model…" : "Checking Claude Code and Codex…"}</p>
        ) : problem ? (
          <ProblemWithRetry problem={problem} onCheck={check} checking={checking} />
        ) : used && thinking ? (
          <Ready used={used} thinking={thinking} />
        ) : thinking && fixing ? (
          <Fix option={fixing} onCheck={check} checking={checking} />
        ) : thinking ? (
          <ChoosePanel title={text.needModel} choices={available(["claude", "codex", "api"])} onCheck={check} checking={checking} />
        ) : null}
      </div>
    </Card>
  );
}

/** A server has no Claude Code or Codex to sign in to (the sign-in opens a Terminal on the Mac): in the web app the thinking model is a key pasted here. */
function available(choices: Choice[]): Choice[] {
  return isWeb() ? choices.filter((choice) => choice === "api") : choices;
}

function Ready({ used, thinking }: { used: ThinkingOption; thinking: Thinking }) {
  const first = thinking.options[0];
  const skipped = first && first.id !== used.id && first.state !== "not_installed" ? first : null;
  return (
    <div className="stack" style={{ gap: 8 }}>
      <div className="row">
        <strong className="selectable">{used.label}: ready</strong>
        {used.model_label ? <Badge title="The model it picks clips with. Change it in Settings.">{used.model_label}</Badge> : null}
        {used.plan ? <Badge>{used.plan} plan</Badge> : null}
      </div>
      {used.id === "claude" ? <p className="muted small">Opus uses your plan fastest.</p> : null}
      {skipped ? <p className="muted small">{skipped.label} is not ready, so {used.label} will be used.</p> : null}
    </div>
  );
}

function ProblemWithRetry({ problem, onCheck, checking }: { problem: Problem; onCheck: () => void; checking: boolean }) {
  return (
    <div className="stack">
      <ErrorNotice problem={problem} />
      <div className="row">
        <Button variant="primary" onClick={onCheck} busy={checking}>
          Check again
        </Button>
      </div>
    </div>
  );
}

/** What to show when a model that is installed cannot be used: signed out, at its limit, or not answering. */
function Fix({ option, onCheck, checking }: { option: ThinkingOption; onCheck: () => void; checking: boolean }) {
  const bridge = useBridge();
  const [opened, setOpened] = useState(false);
  const [failed, setFailed] = useState<Problem | null>(null);

  async function openSignIn() {
    setFailed(null);
    try {
      await bridge.openSignIn(option.id);
      setOpened(true);
    } catch (thrown) {
      setFailed(toProblem(thrown));
    }
  }

  if (option.state === "at_limit") {
    const claude = option.id === "claude";
    const others: Choice[] = available(["claude", "codex", "api"]).filter((choice) => choice !== option.id);
    return (
      <ChoosePanel
        title={claude ? text.atLimit : `Your ${option.label} plan is at its limit.`}
        intro={text.atLimitHelp}
        choices={others}
        onCheck={onCheck}
        checking={checking}
        problem={option.problem}
      />
    );
  }

  if (option.state === "not_signed_in" && option.sign_in) {
    return (
      <div className="stack">
        <div className="notice" role="alert">
          <div className="notice-title">{option.id === "claude" ? text.signedOut : `${option.label} is installed but not signed in.`}</div>
          <div>Sign in with the plan you already pay for. A Terminal window opens with the sign-in ready.</div>
          {opened ? <div className="muted small">Finish signing in in the Terminal window, then press Check again.</div> : null}
        </div>
        {failed ? <ErrorNotice problem={failed} /> : null}
        <div className="row">
          <Button onClick={() => void openSignIn()}>Open sign-in</Button>
          <Button variant="primary" onClick={onCheck} busy={checking}>
            Check again
          </Button>
        </div>
      </div>
    );
  }

  // A key with nothing saved for it, or a model that did not answer: the engine's own words, in the one error shape.
  return (
    <div className="stack">
      {option.problem ? <ErrorNotice problem={option.problem} /> : null}
      <div className="row">
        <Button variant="primary" onClick={onCheck} busy={checking}>
          Check again
        </Button>
      </div>
    </div>
  );
}

/** Pick a model and follow its three steps. */
function ChoosePanel({ title, intro, choices, onCheck, checking, problem }: { title: string; intro?: string; choices: Choice[]; onCheck: () => void; checking: boolean; problem?: Problem | null }) {
  const [choice, setChoice] = useState<Choice>(choices[0]);
  return (
    <div className="stack">
      <div className="notice" role="alert">
        <div className="notice-title">{title}</div>
        {intro ? <div>{intro}</div> : null}
        {problem ? <DetailsToggle problem={problem} /> : null}
      </div>
      {choices.length > 1 ? (
      <div className="choices" role="group" aria-label="Pick a thinking model" style={{ gridTemplateColumns: `repeat(${choices.length}, 1fr)` }}>
        {choices.map((id) => (
          <button key={id} type="button" className="choice" aria-pressed={choice === id} onClick={() => setChoice(id)}>
            <strong>{CHOICE_TITLES[id].title}</strong>
            <span className="muted small">{CHOICE_TITLES[id].note}</span>
          </button>
        ))}
      </div>
      ) : null}
      <Steps choice={choice} onAdded={onCheck} />
      <div className="row">
        <Button variant="primary" onClick={onCheck} busy={checking}>
          Check again
        </Button>
      </div>
    </div>
  );
}

function Steps({ choice, onAdded }: { choice: Choice; onAdded: () => void }) {
  const bridge = useBridge();
  const [error, setError] = useState<Problem | null>(null);
  const [opened, setOpened] = useState<string | null>(null);

  async function run(step: Step) {
    const action = step.action;
    if (!action) return;
    setError(null);
    try {
      if (action.kind === "url" && action.url) await bridge.openUrl(action.url);
      if (action.kind === "sign-in" && action.provider) {
        await bridge.openSignIn(action.provider);
        setOpened(action.provider);
      }
    } catch (thrown) {
      setError(toProblem(thrown));
    }
  }

  return (
    <div className="stack">
      <ol className="steps">
        {stepsFor(choice).map((step, index) => (
          <li key={step.text} style={{ alignItems: step.action?.kind === "api-form" ? "flex-start" : "center" }}>
            <span className="step-number">{index + 1}</span>
            <div className="grow stack" style={{ gap: 8 }}>
              <div className="row">
                <span className="grow">{step.text}</span>
                {step.action && step.action.kind !== "api-form" ? <Button onClick={() => void run(step)}>{step.action.label}</Button> : null}
              </div>
              {step.action?.kind === "api-form" ? <ApiForm onAdded={onAdded} /> : null}
            </div>
          </li>
        ))}
      </ol>
      {opened && choice !== "api" ? <p className="muted small">Finish signing in in the Terminal window, then press Check again.</p> : null}
      {error ? <ErrorNotice problem={error} /> : null}
    </div>
  );
}

function ApiForm({ onAdded }: { onAdded: () => void }) {
  const bridge = useBridge();
  const [presets, setPresets] = useState<ApiPreset[]>([]);
  const [preset, setPreset] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);

  useEffect(() => {
    void bridge.apiPresets().then((list) => {
      setPresets(list);
      setPreset((now) => now || list[0]?.id || "");
    });
  }, [bridge]);

  const chosen = presets.find((candidate) => candidate.id === preset);

  async function add() {
    setBusy(true);
    setError(null);
    try {
      await bridge.addApiProvider(preset, null, key);
      setKey("");
      onAdded();
    } catch (thrown) {
      setError(toProblem(thrown));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="stack"
      style={{ gap: 8 }}
      onSubmit={(event) => {
        event.preventDefault();
        if (key.trim() && !busy) void add();
      }}
    >
      <div className="row">
        <select className="field" aria-label="Service" value={preset} onChange={(event) => setPreset(event.target.value)}>
          {presets.map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.label}
            </option>
          ))}
        </select>
        <input className="field grow" type="password" placeholder="Paste the key" aria-label="API key" autoComplete="off" spellCheck={false} value={key} onChange={(event) => setKey(event.target.value)} />
        <Button type="submit" busy={busy} disabled={!key.trim()}>
          Add key
        </Button>
      </div>
      {chosen ? (
        <button type="button" className="link small" style={{ alignSelf: "flex-start" }} onClick={() => void bridge.openUrl(chosen.keys_at)}>
          Get a {chosen.label} key
        </button>
      ) : null}
      {error ? <ErrorNotice problem={error} /> : null}
    </form>
  );
}
