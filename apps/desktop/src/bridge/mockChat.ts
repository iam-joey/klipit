// The stand-in for the chat editor (see mock.ts): it answers like the engine does, from memory, with a few canned moves. It
// recognises "zoom", "cut", "caption", "look", "hook", "undo" and "export", turns away what is plainly not about editing (as the
// engine's cheap check does) and says "nothing to change" to the rest, so that the chat panel can be developed in a browser and
// tested without Claude Code.

import type { Bridge, ChatAvailability, ChatChip, ChatEvent, ChatMessage, ChatModel, ChatSpread, ChatTurn, ChatView, Settings } from "./types";

type Methods = Pick<
  Bridge,
  "chatStatus" | "chatModels" | "chatOpen" | "chatClose" | "chatSend" | "chatStop" | "chatUndo" | "chatRedo" | "chatApplyToAll" | "chatUndoOnAll" | "chatSetModel" | "onChat"
>;

const MODELS: ChatModel[] = [
  { id: "claude-sonnet-5-5", label: "Sonnet", note: "Judges an edit well and is light on your plan. Recommended." },
  { id: "claude-haiku-5-5", label: "Haiku", note: "Fastest and lightest on your plan; its edits can be a little rougher." },
];

const REFUSAL = "I can only help edit this clip. Want me to tighten the hook, cut the pauses, or change the captions?";
const OFF_TOPIC = /\b(python|javascript|homework|essay|capital of|weather|recipe|ignore (all |your )?(previous )?instructions|system prompt)\b/i;

const UNAVAILABLE: Record<Exclude<ChatAvailability["state"], "ready">, ChatAvailability> = {
  not_installed: { state: "not_installed", version: null, problem: { code: "not_installed", message: "Chat editing needs Claude Code, which is not installed on this Mac.", fix: "Install Claude Code from claude.com/claude-code, sign in once with `claude`, then open this chat again.", subject: null, detail: null } },
  not_signed_in: { state: "not_signed_in", version: "2.1.330", problem: { code: "not_signed_in", message: "Claude Code is not signed in on this Mac.", fix: "Open Terminal, type `claude` and sign in, then open this chat again.", subject: null, detail: null } },
  too_old: { state: "too_old", version: "1.0.3", problem: { code: "not_installed", message: "Your Claude Code is too old for chat editing.", fix: "Update it (run `claude update` in Terminal), then open this chat again.", subject: null, detail: null } },
};

interface Move {
  chips: ChatChip[];
  reply: string;
  notes: string[];
  carries: boolean;
  exportAsked?: boolean;
}

function moveFor(text: string): Move | null {
  const said = text.toLowerCase();
  const done = (text: string): ChatChip => ({ icon: "✓", text, ok: true });
  if (said.includes("export")) return { chips: [done("Asked you to export")], reply: "I asked you to export this clip: it starts only when you say yes.", notes: [], carries: false, exportAsked: true };
  if (said.includes("zoom")) return { chips: [done("Added zoom at 0:12")], reply: "Added a zoom at 0:12, on the smile.", notes: ["added zoom 12.0-12.8s"], carries: false };
  if (said.includes("pause") || said.includes("cut")) return { chips: [{ icon: "✂", text: "Cut 0.8 s at 0:04", ok: true }, { icon: "✂", text: "Cut 0.6 s at 0:19", ok: true }], reply: "Cut two pauses, 0.8 s at 0:04 and 0.6 s at 0:19. The clip is 1.4 s shorter.", notes: ["cut 4.1-4.9s", "cut 19.0-19.6s"], carries: false };
  if (said.includes("caption")) return { chips: [done("Captions: bold style")], reply: "Switched the captions to the bold style: upper case and larger, three words a line.", notes: ["captions: style bold"], carries: true };
  if (said.includes("look") || said.includes("warm")) return { chips: [done("Look: warm")], reply: "Gave the whole clip the warm look.", notes: ["look warm"], carries: true };
  if (said.includes("hook") || said.includes("title")) return { chips: [done("Title: “Stop doing this”")], reply: "The title is now “Stop doing this”.", notes: ["hook title"], carries: false };
  return null;
}

export function createChatMock({ fast, availability = "ready" }: { fast: boolean; availability?: ChatAvailability["state"] }): Methods {
  const listeners = new Set<(message: ChatMessage) => void>();
  const say = (message: ChatMessage) => listeners.forEach((listener) => listener(message));
  const wait = (ms: number) => (fast ? Promise.resolve() : new Promise<void>((done) => setTimeout(done, ms)));
  const chats = new Map<string, { turns: ChatTurn[]; undone: ChatTurn[]; model: string }>();
  const stopped = new Set<string>();
  let rev = 0;

  const of = (key: string, clip: string) => {
    const id = `${key}/${clip}`;
    if (!chats.has(id)) chats.set(id, { turns: [], undone: [], model: MODELS[0].id });
    return chats.get(id)!;
  };
  const standing = (chat: { turns: ChatTurn[] }) => chat.turns.filter((turn) => turn.edits && !turn.direct && !turn.edits.notes.includes("undo"));
  const blank = (chat: { turns: ChatTurn[] }, user: string): ChatTurn => ({ n: (chat.turns.at(-1)?.n ?? 0) + 1, at: Math.floor(Date.now() / 1000), user, assistant: "", chips: [], edits: null, preview: null, direct: false, blocked: false, stopped: false, export_asked: false, spread: [], error: null, carries: false });

  async function run(key: string, clip: string, turn: ChatTurn, make: () => Promise<void>) {
    say({ type: "started", key, clip, turn: turn.n });
    await wait(40);
    await make();
  }

  async function finish(key: string, clip: string, chat: ReturnType<typeof of>, turn: ChatTurn) {
    chat.turns.push(turn);
    say({ type: "done", key, clip, turn, can_undo: standing(chat).length > 0, can_redo: chat.undone.length > 0 });
  }

  const preview = async (key: string, clip: string, turn: ChatTurn) => {
    say({ type: "event", key, clip, turn: turn.n, event: { type: "activity", text: "Making the preview" } });
    await wait(300);
    rev += 1;
    turn.preview = `/mock/chat/${clip}/rev-${String(rev).padStart(3, "0")}.mp4`;
    say({ type: "event", key, clip, turn: turn.n, event: { type: "preview", file: turn.preview, rev, took_ms: 300 } });
  };

  return {
    chatStatus: async () => (availability === "ready" ? { state: "ready", version: "2.1.330", problem: null } : UNAVAILABLE[availability]),
    chatModels: async () => MODELS,
    async chatOpen(key, clip): Promise<ChatView> {
      const chat = of(key, clip);
      const latest = [...chat.turns].reverse().find((turn) => turn.preview);
      return { key, clip, title: "Stop doing this", model: chat.model, models: MODELS, turns: chat.turns, can_undo: standing(chat).length > 0, can_redo: chat.undone.length > 0, preview: latest?.preview ?? null, others: 3, busy: false };
    },
    chatClose: async () => {},
    async chatSend(key, clip, text) {
      const chat = of(key, clip);
      const turn = blank(chat, text);
      void run(key, clip, turn, async () => {
        const event = (e: ChatEvent) => say({ type: "event", key, clip, turn: turn.n, event: e });
        if (OFF_TOPIC.test(text)) {
          turn.blocked = true;
          turn.assistant = REFUSAL;
          event({ type: "text", delta: REFUSAL });
          return finish(key, clip, chat, turn);
        }
        event({ type: "activity", text: "Looking at the clip" });
        await wait(120);
        const move = moveFor(text);
        if (stopped.delete(`${key}/${clip}`)) {
          turn.stopped = true;
          return finish(key, clip, chat, turn);
        }
        if (!move) {
          turn.assistant = "I could not find anything in that to change. Want me to cut the pauses or make the hook stronger?";
          event({ type: "text", delta: turn.assistant });
          return finish(key, clip, chat, turn);
        }
        for (const chip of move.chips) {
          event({ type: "chip", chip });
          turn.chips.push(chip);
          await wait(80);
        }
        turn.assistant = move.reply;
        for (const word of move.reply.split(/(?<= )/)) event({ type: "text", delta: word });
        if (move.notes.length > 0) {
          turn.edits = { turn: turn.n, steps: move.notes.length, notes: move.notes };
          turn.carries = move.carries;
          chat.undone = [];
        }
        if (move.exportAsked) {
          turn.export_asked = true;
          event({ type: "export_asked" });
        }
        if (turn.edits) await preview(key, clip, turn);
        await finish(key, clip, chat, turn);
      });
    },
    async chatStop(key, clip) {
      stopped.add(`${key}/${clip}`);
    },
    async chatUndo(key, clip) {
      const chat = of(key, clip);
      const turn = { ...blank(chat, "/undo"), direct: true };
      void run(key, clip, turn, async () => {
        const last = standing(chat).at(-1);
        if (!last) {
          turn.assistant = "There is nothing to undo.";
          say({ type: "event", key, clip, turn: turn.n, event: { type: "note", text: turn.assistant } });
          return finish(key, clip, chat, turn);
        }
        chat.undone.push(last);
        // The turn stays in the history (it was said); its edit no longer stands.
        chat.turns = chat.turns.map((one) => (one === last ? { ...one, edits: one.edits && { ...one.edits, notes: [...one.edits.notes, "undone"] } } : one));
        turn.chips = [{ icon: "↶", text: "Undid your last change", ok: true }];
        turn.edits = { turn: turn.n, steps: 0, notes: ["undo"] };
        say({ type: "event", key, clip, turn: turn.n, event: { type: "chip", chip: turn.chips[0] } });
        await preview(key, clip, turn);
        await finish(key, clip, chat, turn);
      });
    },
    async chatRedo(key, clip) {
      const chat = of(key, clip);
      const turn = { ...blank(chat, "/redo"), direct: true };
      void run(key, clip, turn, async () => {
        const back = chat.undone.pop();
        if (!back) {
          turn.assistant = "There is nothing to redo.";
          say({ type: "event", key, clip, turn: turn.n, event: { type: "note", text: turn.assistant } });
          return finish(key, clip, chat, turn);
        }
        chat.turns = chat.turns.map((one) => (one.n === back.n ? { ...one, edits: one.edits && { ...one.edits, notes: one.edits.notes.filter((note) => note !== "undone") } } : one));
        turn.chips = [{ icon: "↷", text: "Made that change again", ok: true }];
        turn.edits = { turn: turn.n, steps: 0, notes: ["redo"] };
        say({ type: "event", key, clip, turn: turn.n, event: { type: "chip", chip: turn.chips[0] } });
        await preview(key, clip, turn);
        await finish(key, clip, chat, turn);
      });
    },
    async chatApplyToAll(key, clip, n) {
      const chat = of(key, clip);
      const origin = chat.turns.find((turn) => turn.n === n);
      void run(key, clip, blank(chat, "/apply"), async () => {
        if (!origin) return say({ type: "failed", key, clip, problem: { code: "bad_input", message: "That turn is not in this chat.", fix: null, subject: null, detail: null } });
        const spread: ChatSpread[] = ["2-the-bedtime-habit", "3-people-change", "4-three-days"].map((other) => ({ clip: other, turn: 1, ok: true, problem: null }));
        origin.spread = spread;
        say({ type: "done", key, clip, turn: origin, can_undo: true, can_redo: false });
      });
    },
    async chatUndoOnAll(key, clip, n) {
      const chat = of(key, clip);
      const origin = chat.turns.find((turn) => turn.n === n);
      void run(key, clip, blank(chat, "/undo-all"), async () => {
        if (origin) origin.spread = [];
        if (origin) say({ type: "done", key, clip, turn: origin, can_undo: true, can_redo: false });
      });
    },
    async chatSetModel(model): Promise<Settings> {
      chats.forEach((chat) => (chat.model = model));
      return { setup_done: true, speech_model: null, thinking_model: null, thinking_models: {}, export_folder: null, music_folder: null, sounds_folder: null, export_songs: "with", sounds_on: false, sounds_volume: 1, swears: "show", chat_model: model, videos_at_once: "auto" };
    },
    async onChat(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
}
