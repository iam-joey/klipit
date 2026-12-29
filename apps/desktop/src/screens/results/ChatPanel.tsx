import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import type { Card, ChatModel, ChatTurn, Problem } from "../../bridge/types";
import { useBridge, useSubscription } from "../../context";
import { chatModelLine } from "../../lib/cost";
import { apply, EMPTY, fromView, sending, systemLine, type ChatState } from "../../lib/chat";
import { versioned } from "../../lib/platform";
import { toProblem } from "../../lib/problem";
import { Button, ErrorNotice, Spinner } from "../../ui";

const MOST_CHARS = 1500;
const SUGGESTIONS = ["Make the hook stronger", "Cut pauses", "Bigger captions"];

/** Whether Claude Code can be used, from asking the engine once when the panel opens. */
type Availability = { state: "checking" } | { state: "ready" } | { state: "unavailable"; problem: Problem };

/**
 * The chat editor for one clip, next to the list of clips: the clip's preview, what was said, what was done (one friendly line
 * for each change), a few things to try, and a box to say what to change. Nothing here edits: it only says things to the engine
 * and shows what comes back.
 */
export function ChatPanel({
  videoKey,
  card,
  onClose,
  onEdited,
  onExport,
}: {
  videoKey: string;
  card: Card;
  onClose: () => void;
  /** The clip's file changed (an edit, an undo): the card's own preview is no longer what it looks like. */
  onEdited: (clip: string) => void;
  /** The person pressed Export after the model asked: the one way an export starts from the chat. */
  onExport: (clip: string) => void;
}) {
  const bridge = useBridge();
  const clip = card.id;
  const [state, setState] = useState<ChatState>(EMPTY);
  const [available, setAvailable] = useState<Availability>({ state: "checking" });
  const [opened, setOpened] = useState(false);
  const [models, setModels] = useState<ChatModel[]>([]);
  const [model, setModel] = useState("");
  const [others, setOthers] = useState(0);
  const [title, setTitle] = useState(card.title);
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<Problem | null>(null);
  const thread = useRef<HTMLDivElement>(null);
  const edited = useRef(onEdited);
  edited.current = onEdited;
  // Opening and closing go to the engine one after the other, so that a chat opened again at once (the window may run this
  // effect twice in development) is not closed by the close that belongs to the first.
  const queue = useRef<Promise<unknown>>(Promise.resolve());

  // Opening the chat: what was said before, and whether Claude Code can be used. Leaving it ends its program.
  useEffect(() => {
    let live = true;
    setState(EMPTY);
    setOpened(false);
    setAvailable({ state: "checking" });
    void bridge.chatStatus().then(
      (status) => live && setAvailable(status.state === "ready" ? { state: "ready" } : { state: "unavailable", problem: status.problem ?? { code: "not_installed", message: "Chat editing is not available.", fix: null, subject: null, detail: null } }),
      (thrown) => live && setAvailable({ state: "unavailable", problem: toProblem(thrown) }),
    );
    const opening = queue.current.then(() => bridge.chatOpen(videoKey, clip));
    queue.current = opening.catch(() => {});
    void opening.then(
      (view) => {
        if (!live) return;
        setState(fromView(view));
        setModels(view.models);
        setModel(view.model);
        setOthers(view.others);
        setTitle(view.title || card.title);
        setOpened(true);
      },
      (thrown) => live && setProblem(toProblem(thrown)),
    );
    return () => {
      live = false;
      queue.current = queue.current.then(() => bridge.chatClose(videoKey, clip)).catch(() => {});
    };
  }, [bridge, videoKey, clip, card.title]);

  useSubscription(bridge.onChat, (message) => {
    if (message.key !== videoKey || message.clip !== clip) return;
    setState((now) => apply(now, message));
    if (message.type === "done" && message.turn.edits) edited.current(clip);
  });

  useEffect(() => {
    const box = thread.current;
    if (box) box.scrollTop = box.scrollHeight;
  }, [state.turns.length, state.live?.reply, state.live?.chips.length]);

  const busy = state.live !== null;
  const ready = available.state === "ready" && opened;

  async function run(work: () => Promise<void>) {
    setProblem(null);
    try {
      await work();
    } catch (thrown) {
      setState((now) => ({ ...now, live: null }));
      setProblem(toProblem(thrown));
    }
  }

  function send(said: string) {
    const clean = said.trim();
    if (!clean || busy || !ready) return;
    setText("");
    setState((now) => sending(now, clean));
    void run(() => bridge.chatSend(videoKey, clip, clean));
  }

  function press(event: FormEvent) {
    event.preventDefault();
    send(text);
  }

  function key(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      send(text);
    }
  }

  function direct(user: "/undo" | "/redo", work: () => Promise<void>) {
    setState((now) => sending(now, user));
    void run(work);
  }

  async function choose(next: string) {
    setModel(next);
    await run(async () => void (await bridge.chatSetModel(next)));
  }

  const previewFile = state.preview?.file ?? null;
  const previewSrc = previewFile ? versioned(bridge.assetUrl(previewFile), state.preview?.rev ?? 0) : card.preview ? versioned(bridge.assetUrl(card.preview), card.preview_version) : null;
  const makingPreview = state.live?.activity === "Making the preview";

  return (
    <aside className="chat" aria-label="Chat editor">
      <header className="chat-head">
        <div className="grow">
          <strong>Edit with chat</strong>
          <div className="muted small chat-title">{title}</div>
        </div>
        {models.length > 0 ? (
          <select className="field" value={model} onChange={(e) => void choose(e.target.value)} disabled={busy} aria-label="Model the chat runs on" title={models.find((m) => m.id === model)?.note}>
            {models.map((m) => (
              <option key={m.id} value={m.id}>{chatModelLine(m)}</option>
            ))}
          </select>
        ) : null}
        <Button variant="plain" onClick={onClose} aria-label="Close the chat">
          Close
        </Button>
      </header>

      <div className="chat-preview">
        {previewSrc ? <video key={previewSrc} controls preload="metadata" src={previewSrc} aria-label="Preview of the clip with your edits" /> : <span>No preview yet</span>}
        {makingPreview ? (
          <div className="chat-preview-busy" role="status">
            <Spinner /> Making a new preview…
          </div>
        ) : null}
      </div>
      {!state.preview && state.turns.some((turn) => turn.edits) ? <p className="muted small">The preview above is the clip before your edits. A new one is made after the next change.</p> : null}

      {available.state === "unavailable" ? (
        <div className="stack">
          <ErrorNotice problem={available.problem} />
          <div>
            <Button onClick={() => {
              setAvailable({ state: "checking" });
              void bridge.chatStatus().then((status) => setAvailable(status.state === "ready" ? { state: "ready" } : { state: "unavailable", problem: status.problem ?? available.problem }), (thrown) => setAvailable({ state: "unavailable", problem: toProblem(thrown) }));
            }}>
              Check again
            </Button>
          </div>
        </div>
      ) : null}

      <div className="chat-thread" ref={thread} role="log" aria-label="Conversation" aria-live="polite">
        {state.turns.length === 0 && !state.live ? <p className="muted small chat-empty">Say what to change in this clip, in your own words. I can cut, zoom, change the captions, the look or the title, and undo any of it.</p> : null}
        {state.turns.map((turn) => (
          <TurnView key={turn.n} turn={turn} others={others} busy={busy} onApply={() => void run(() => bridge.chatApplyToAll(videoKey, clip, turn.n))} onUndoAll={() => void run(() => bridge.chatUndoOnAll(videoKey, clip, turn.n))} />
        ))}
        {state.live ? <LiveView live={state.live} /> : null}
      </div>

      {state.exportAsked ? (
        <div className="notice" role="status">
          <div className="notice-title">Export this clip?</div>
          <div className="muted small">Nothing is exported until you say so.</div>
          <div className="row">
            <Button variant="primary" onClick={() => { setState((now) => ({ ...now, exportAsked: false })); onExport(clip); }}>
              Export this clip
            </Button>
            <Button onClick={() => setState((now) => ({ ...now, exportAsked: false }))}>Not now</Button>
          </div>
        </div>
      ) : null}
      {problem ? <ErrorNotice problem={problem} /> : null}
      {state.problem ? <ErrorNotice problem={state.problem} /> : null}

      <div className="chat-suggest wrap" aria-label="Things to try">
        {SUGGESTIONS.map((suggestion) => (
          <button key={suggestion} type="button" className="chip-button" disabled={busy || !ready} onClick={() => send(suggestion)}>
            {suggestion}
          </button>
        ))}
        <button type="button" className="chip-button" disabled={busy || !ready || !state.canUndo} onClick={() => direct("/undo", () => bridge.chatUndo(videoKey, clip))}>
          Undo
        </button>
        {state.canRedo ? (
          <button type="button" className="chip-button" disabled={busy || !ready} onClick={() => direct("/redo", () => bridge.chatRedo(videoKey, clip))}>
            Redo
          </button>
        ) : null}
      </div>

      <form className="chat-compose" onSubmit={press}>
        <textarea
          className="field"
          rows={2}
          maxLength={MOST_CHARS}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={key}
          disabled={!ready || busy}
          placeholder={ready ? "Zoom in when he smiles…" : "Chat is not available yet"}
          aria-label="Say what to change"
        />
        {busy ? (
          <Button onClick={() => void bridge.chatStop(videoKey, clip).catch((thrown) => setProblem(toProblem(thrown)))}>Stop</Button>
        ) : (
          <Button variant="primary" type="submit" disabled={!ready || text.trim() === ""}>
            Send
          </Button>
        )}
      </form>
    </aside>
  );
}

function Chips({ chips }: { chips: { icon: string; text: string; ok: boolean }[] }) {
  if (chips.length === 0) return null;
  return (
    <div className="chat-chips wrap">
      {chips.map((chip, index) => (
        <span key={index} className={`chat-chip ${chip.ok ? "" : "failed"}`}>
          <span aria-hidden>{chip.icon}</span> {chip.text}
        </span>
      ))}
    </div>
  );
}

function TurnView({ turn, others, busy, onApply, onUndoAll }: { turn: ChatTurn; others: number; busy: boolean; onApply: () => void; onUndoAll: () => void }) {
  const system = systemLine(turn);
  if (turn.direct) {
    return (
      <div className="chat-system" aria-label={turn.user === "/undo" ? "Undo" : turn.user === "/redo" ? "Redo" : "Applied to the other clips"}>
        <Chips chips={turn.chips} />
        {system ? <span className="muted small">{system}</span> : null}
      </div>
    );
  }
  const applied = turn.spread.filter((one) => one.ok).length;
  return (
    <div className="chat-turn">
      <div className="chat-user selectable">{turn.user}</div>
      <div className="chat-reply">
        <Chips chips={turn.chips} />
        {turn.assistant ? <p className="selectable">{turn.assistant}</p> : null}
        {turn.stopped ? <p className="muted small">Stopped. What it already changed stays; Undo takes it back.</p> : null}
        {turn.error ? <p className="chat-error small">That did not work: {turn.error}</p> : null}
        {turn.carries && others > 0 && turn.spread.length === 0 ? (
          <Button variant="plain" disabled={busy} onClick={onApply}>
            Apply to the other {others} {others === 1 ? "clip" : "clips"}
          </Button>
        ) : null}
        {turn.spread.length > 0 ? (
          <div className="row small">
            <span className="muted">Also applied to {applied} other {applied === 1 ? "clip" : "clips"}. Their previews update when you export.</span>
            <Button variant="plain" disabled={busy} onClick={onUndoAll}>
              Undo on those
            </Button>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function LiveView({ live }: { live: NonNullable<ChatState["live"]> }) {
  return (
    <div className="chat-turn" aria-busy="true">
      {live.user && live.user !== "/undo" && live.user !== "/redo" ? <div className="chat-user selectable">{live.user}</div> : null}
      <div className="chat-reply">
        <Chips chips={live.chips} />
        {live.reply ? <p className="selectable">{live.reply}</p> : null}
        {live.notes.map((note, index) => (
          <p key={index} className="muted small">{note}</p>
        ))}
        {live.activity ? (
          <div className="row muted small" role="status">
            <Spinner /> {live.activity}…
          </div>
        ) : null}
      </div>
    </div>
  );
}
