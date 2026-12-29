import { describe, expect, it } from "vitest";
import type { ChatMessage, ChatTurn, ChatView } from "../bridge/types";
import { apply, EMPTY, fromView, sending, systemLine } from "./chat";

const turn = (patch: Partial<ChatTurn>): ChatTurn => ({ n: 1, at: 0, user: "zoom in", assistant: "Done.", chips: [], edits: null, preview: null, direct: false, blocked: false, stopped: false, export_asked: false, spread: [], error: null, carries: false, ...patch });
const msg = (m: Partial<ChatMessage> & { type: ChatMessage["type"] }) => ({ key: "v", clip: "c", turn: 1, ...m }) as ChatMessage;

describe("the chat state", () => {
  it("follows a turn from the first word to the end: activity, friendly lines, the answer, the new preview", () => {
    let state = sending(EMPTY, "Zoom in when he smiles");
    expect(state.live).toMatchObject({ n: 1, user: "Zoom in when he smiles", activity: "Thinking" });
    state = apply(state, msg({ type: "started", turn: 1 }));
    state = apply(state, msg({ type: "event", event: { type: "activity", text: "Reading the transcript" } }));
    expect(state.live?.activity).toBe("Reading the transcript");
    state = apply(state, msg({ type: "event", event: { type: "chip", chip: { icon: "✓", text: "Added zoom at 0:12", ok: true } } }));
    state = apply(state, msg({ type: "event", event: { type: "text", delta: "Added a " } }));
    state = apply(state, msg({ type: "event", event: { type: "text", delta: "zoom." } }));
    expect(state.live).toMatchObject({ reply: "Added a zoom.", activity: "", chips: [{ text: "Added zoom at 0:12" }] });
    state = apply(state, msg({ type: "event", event: { type: "activity", text: "Making the preview" } }));
    state = apply(state, msg({ type: "event", event: { type: "preview", file: "/p/rev-001.mp4", rev: 1, took_ms: 9000 } }));
    expect(state.preview).toEqual({ file: "/p/rev-001.mp4", rev: 1 });
    state = apply(state, msg({ type: "done", turn: turn({ assistant: "Added a zoom.", edits: { turn: 1, steps: 1, notes: ["added zoom"] }, preview: "/p/rev-001.mp4" }), can_undo: true, can_redo: false } as Partial<ChatMessage> & { type: "done" }));
    expect(state.live).toBeNull();
    expect(state.turns).toHaveLength(1);
    expect(state.canUndo).toBe(true);
  });

  it("replaces a turn that comes again (a change applied to the other clips) and does not add it twice", () => {
    let state = { ...EMPTY, turns: [turn({ n: 1, carries: true })] };
    state = apply(state, msg({ type: "done", turn: turn({ n: 1, carries: true, spread: [{ clip: "2", turn: 1, ok: true, problem: null }] }), can_undo: true, can_redo: false } as Partial<ChatMessage> & { type: "done" }));
    expect(state.turns).toHaveLength(1);
    expect(state.turns[0].spread).toHaveLength(1);
  });

  it("keeps a failure to show and ends the turn that was running", () => {
    let state = sending(EMPTY, "cut it");
    state = apply(state, msg({ type: "failed", problem: { code: "not_installed", message: "Claude Code is not installed.", fix: null, subject: null, detail: null } } as Partial<ChatMessage> & { type: "failed" }));
    expect(state.live).toBeNull();
    expect(state.problem?.message).toBe("Claude Code is not installed.");
    // The next thing said clears it.
    expect(sending(state, "again").problem).toBeNull();
  });

  it("asks the person to export, and forgets the question when they say something else", () => {
    let state = apply(sending(EMPTY, "export it"), msg({ type: "event", event: { type: "export_asked" } }));
    expect(state.exportAsked).toBe(true);
    state = sending(state, "wait, first make the hook shorter");
    expect(state.exportAsked).toBe(false);
  });

  it("starts from the chat as it was left", () => {
    const view: ChatView = { key: "v", clip: "c", title: "t", model: "m", models: [], turns: [turn({ n: 1 }), turn({ n: 2, export_asked: true })], can_undo: true, can_redo: false, preview: "/p/rev-002.mp4", others: 2, busy: false };
    const state = fromView(view);
    expect(state.turns).toHaveLength(2);
    expect(state.exportAsked).toBe(true);
    expect(state.preview?.file).toBe("/p/rev-002.mp4");
  });

  it("says what a button did in a line of its own", () => {
    expect(systemLine(turn({ user: "/undo", direct: true, edits: { turn: 2, steps: 0, notes: ["undo"] } }))).toBeNull();
    expect(systemLine(turn({ user: "/undo", direct: true, assistant: "There is nothing to undo." }))).toBe("There is nothing to undo.");
    expect(systemLine(turn({ user: "Applied from another clip: look warm", direct: true }))).toBe("Applied from another clip: look warm");
    expect(systemLine(turn({}))).toBeNull();
  });
});
