// What the chat panel knows about one conversation, as a plain state that `chat` messages from the engine move along.
// Kept apart from the component so that it can be tested by feeding it messages (see chat.test.ts).

import type { ChatChip, ChatMessage, ChatTurn, ChatView, Problem } from "../bridge/types";

/** A turn that is running now: what has arrived of it so far. */
export interface LiveTurn {
  n: number;
  /** What the person said; "/undo" and "/redo" for the buttons. */
  user: string;
  reply: string;
  chips: ChatChip[];
  /** What it is doing now: "Reading the transcript". */
  activity: string;
  notes: string[];
}

export interface ChatState {
  turns: ChatTurn[];
  live: LiveTurn | null;
  canUndo: boolean;
  canRedo: boolean;
  /** The newest preview of the clip as it is now. */
  preview: { file: string; rev: number } | null;
  /** The model asked the person to export, and they have not answered. */
  exportAsked: boolean;
  /** The last turn failed or a message could not be sent. */
  problem: Problem | null;
}

export const EMPTY: ChatState = { turns: [], live: null, canUndo: false, canRedo: false, preview: null, exportAsked: false, problem: null };

export function fromView(view: ChatView): ChatState {
  const asked = view.turns.at(-1)?.export_asked ?? false;
  return { ...EMPTY, turns: view.turns, canUndo: view.can_undo, canRedo: view.can_redo, preview: view.preview ? { file: view.preview, rev: 0 } : null, exportAsked: asked };
}

const nextNumber = (state: ChatState) => (state.turns.at(-1)?.n ?? 0) + 1;

/** The person has just said something (before the engine confirms it started). */
export function sending(state: ChatState, user: string): ChatState {
  return { ...state, problem: null, exportAsked: false, live: { n: nextNumber(state), user, reply: "", chips: [], activity: "Thinking", notes: [] } };
}

/** Moves the state along by one message from the engine. Messages about another clip are not for this state. */
export function apply(state: ChatState, message: ChatMessage): ChatState {
  switch (message.type) {
    case "started":
      return { ...state, problem: null, live: state.live ? { ...state.live, n: message.turn } : { n: message.turn, user: "", reply: "", chips: [], activity: "Thinking", notes: [] } };
    case "event": {
      const live = state.live ?? { n: message.turn, user: "", reply: "", chips: [], activity: "Thinking", notes: [] };
      const event = message.event;
      switch (event.type) {
        case "text":
          return { ...state, live: { ...live, reply: live.reply + event.delta, activity: "" } };
        case "activity":
          return { ...state, live: { ...live, activity: event.text } };
        case "chip":
          return { ...state, live: { ...live, chips: [...live.chips, event.chip] } };
        case "note":
          return { ...state, live: { ...live, notes: [...live.notes, event.text] } };
        case "preview":
          return { ...state, preview: { file: event.file, rev: event.rev }, live: { ...live, activity: "" } };
        case "export_asked":
          return { ...state, exportAsked: true };
      }
      return state;
    }
    case "done": {
      // A turn is added, or replaced when it is one that already stands (a change was applied to the other clips).
      const at = state.turns.findIndex((turn) => turn.n === message.turn.n);
      const turns = at >= 0 ? state.turns.map((turn, index) => (index === at ? message.turn : turn)) : [...state.turns, message.turn];
      return { ...state, turns, live: null, canUndo: message.can_undo, canRedo: message.can_redo, exportAsked: state.exportAsked || message.turn.export_asked, preview: message.turn.preview ? { file: message.turn.preview, rev: state.preview ? state.preview.rev + 1 : 1 } : state.preview };
    }
    case "failed":
      return { ...state, live: null, problem: message.problem };
  }
}

/** The line shown for a turn that came from a button or a spread, not from the person typing. */
export function systemLine(turn: ChatTurn): string | null {
  if (turn.user === "/undo") return turn.edits ? null : turn.assistant || "There is nothing to undo.";
  if (turn.user === "/redo") return turn.edits ? null : turn.assistant || "There is nothing to redo.";
  if (turn.direct) return turn.user;
  return null;
}
