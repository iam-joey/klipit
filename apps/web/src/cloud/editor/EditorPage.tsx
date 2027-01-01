// The editor of one finished clip: the picture as it will be, the clip as a bar of parts to cut and trim, the words, and how the captions look.
// Every change is a patch to the clip's document, sent with the rev it was made on; Undo and Redo are the server's. Only Export makes a video.
// A phone has all of it too: the picture on top, and one tool at a time in a panel below it, chosen by the tabs at the bottom.

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { applyPatch, MOST_MOTION, removeOverlayPatch, wordsMotionPatch, type EditDoc, type Patch, type Placed, HOOK_TEXT } from "@editdoc/index.ts";
import { CloudError } from "../../bridge/cloudApi";
import type { Problem, StudioLook } from "../../bridge/types";
import { useShortcuts } from "../../lib/shortcuts";
import { leadOfClip, leadSeconds } from "../../lib/studio";
import { captionStyleNames } from "../../screens/studio/captionsKit";
import { StudioPreview, type PreviewHandle, type PreviewInsert } from "../../screens/studio/Preview";
import { Button, Card, ErrorNotice, PageHeader, Spinner, Switch } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { ShortcutsDialog, ShortcutsLink } from "../../ui/Shortcuts";
import { creditsChanged } from "../credits";
import { paths } from "../paths";
import { useServices } from "../services";
import { AiBox } from "./AiBox";
import { BrollBox } from "./BrollBox";
import { OpeningWords, Punches, type Switched } from "./CleanBox";
import { HooksBox } from "./HooksBox";
import { MotionBox, motionSays, motionShown } from "./MotionBox";
import { bringBackAll, cutAgain, cutWords, MOST_PARTS, setStrength } from "./cuts";
import { CutList } from "./CutList";
import { LogoBox } from "./LogoBox";
import { LookBox } from "./LookBox";
import { TemplateBox } from "./TemplateBox";
import { useAi } from "./useAi";
import type { AiSuggestion, Edit, EditMedia, EditsApi } from "./edits";
import { clock, hideWords, limitSaid, momentAt, move, partAt, partOf, parts as partsOf, lowerForPreview, remove, setTitle, setWord, split, trim, wordAt, highlight } from "./model";
import { Timeline } from "./Timeline";
import { Transcript } from "./Transcript";
import { usePhone } from "./useMediaQuery";
import { cleanedUrl, VoiceBox, type Heard } from "./VoiceBox";
import "./editor.css";

function asProblem(error: unknown): Problem {
  if (!(error instanceof CloudError)) return { code: "editor", message: "That did not work.", fix: "Reload the page and try again.", subject: null, detail: null };
  // A change refused for one of the document's limits is told of as what the person can do about it.
  const limit = error.code === "bad_edit" ? limitSaid(error.fix ?? "") : null;
  return { code: error.code, message: limit ?? error.message, fix: limit ? null : error.fix, subject: null, detail: error.detail };
}

type Tab = "trim" | "words" | "motion" | "cuts" | "style" | "broll" | "hooks" | "ai";

/** The panel under a phone's picture, and the tabs that choose what is in it. Every tool stays mounted, so that it is as it was left. */
function PhonePanel({ tabs, tab, setTab, still, asking, startTall }: { tabs: [Tab, string, ReactNode][]; tab: Tab; setTab: (tab: Tab) => void; /** A suggestion of the AI is looked at: only its tool can be touched. */ still: boolean; /** The AI is working: its tool says so, also when it was asked from another. */ asking: boolean; /** Open with the panel at its bigger size. */ startTall?: boolean }) {
  useEffect(() => {
    if (asking) setTab("ai");
  }, [asking, setTab]);
  const [tall, setTall] = useState(!!startTall);
  /** Where a pull on the panel's handle started. */
  const from = useRef<number | null>(null);
  return (
    <>
      <section className="phone-sheet" data-tall={tall || undefined}>
        <button
          type="button"
          className="sheet-handle"
          aria-label={tall ? "Make the panel smaller" : "Make the panel bigger"}
          aria-expanded={tall}
          onPointerDown={(event) => {
            from.current = event.clientY;
            event.currentTarget.setPointerCapture?.(event.pointerId);
          }}
          onPointerUp={(event) => {
            const pulled = event.clientY - (from.current ?? event.clientY);
            from.current = null;
            setTall((was) => (Math.abs(pulled) < 20 ? !was : pulled < 0));
          }}
          // The keyboard's press has no pointer.
          onClick={(event) => event.detail === 0 && setTall((was) => !was)}
        />
        {still && tab !== "ai" ? <p className="notice small sheet-note">Apply or discard the suggestion first (in Ask AI).</p> : null}
        {tabs.map(([key, , tool]) => (
          <div key={key} role="tabpanel" id={`panel-${key}`} aria-labelledby={`tab-${key}`} className={`sheet-body ${key}`} hidden={tab !== key} inert={still && key !== "ai"}>
            {tool}
          </div>
        ))}
      </section>
      {/* One stop for the keyboard's Tab key: the arrows go from tool to tool. */}
      <div
        className="phone-tabs"
        role="tablist"
        aria-label="What to change"
        onKeyDown={(event) => {
          const by = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
          if (!by) return;
          event.preventDefault();
          const [next] = tabs[(tabs.findIndex(([key]) => key === tab) + by + tabs.length) % tabs.length]!;
          setTab(next);
          document.getElementById(`tab-${next}`)?.focus();
        }}
      >
        {tabs.map(([key, label]) => (
          <button key={key} type="button" role="tab" id={`tab-${key}`} aria-controls={`panel-${key}`} aria-selected={tab === key} tabIndex={tab === key ? 0 : -1} onClick={() => setTab(key)}>
            {label}
          </button>
        ))}
      </div>
    </>
  );
}

/** A change on its way: what the person would call it, how it is made on the newest document, and whether it can be made again on another's version
 * (not an undo, which would take theirs back). */
interface Change {
  label: string;
  work: (now: Edit) => Promise<Edit | null>;
  again: boolean;
}

/** Changes that are not saved, and why: the server could not be reached, or somebody else's version came first. */
interface Held {
  why: "offline" | "conflict";
  changes: Change[];
}

const offline = (error: unknown) => error instanceof CloudError && error.status === 0;
const code = (error: unknown) => (error instanceof CloudError ? error.code : null);

/** A preview's link works for at least this long, and a little: it is asked for afresh. */
const MEDIA_MS = 25 * 60_000;
const NO_MEDIA: EditMedia = { videoUrl: null, start: 0 };

/** What "Suggest from what is said" asks the AI: shown as a suggestion like any other, to apply or not. */
const SUGGEST_MOTION = "Add motion graphics where a number, a list or a line worth quoting is said.";

/** A style's name as a person reads it: "giant_caps" is "Giant caps". */
const styleTitle = (name: string) => `${name.slice(0, 1).toUpperCase()}${name.slice(1).replace(/_/g, " ")}`;

function TitleBox({ lines, onSave }: { lines: string[]; onSave: (text: string) => void }) {
  const [text, setText] = useState(lines.join("\n"));
  return <textarea className="field" rows={2} aria-label="Title" placeholder="Type a title" maxLength={200} value={text} onChange={(event) => setText(event.target.value)} onBlur={() => onSave(text)} />;
}

function Editor({ api, jobId, clip }: { api: EditsApi; jobId: string; clip: number }) {
  const navigate = useNavigate();
  const { brand } = useServices();
  /** What was switched off of the clean look, to be brought back by the same switch. */
  const switched = useRef<Switched>({}).current;
  const [edit, setEdit] = useState<Edit | null>(null);
  const [media, setMedia] = useState<EditMedia | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [saving, setSaving] = useState(0);
  const [time, setTime] = useState(0);
  const [dialog, setDialog] = useState<"export" | "reset" | "keys" | null>(null);
  const [exporting, setExporting] = useState(false);
  const preview = useRef<PreviewHandle>(null);
  // Which sound the preview plays when there is a cleaned one: a way of listening, not a change to the clip.
  const [heard, setHeard] = useState<Heard>("after");
  const phone = usePhone();
  /** The words chosen in the transcript. */
  const [selected, setSelected] = useState<string[]>([]);
  /** The tool a phone's panel shows. */
  // Opened to check the cuts (the link on the video's page): they are what is shown first.
  const checking = useSearchParams()[0].get("view") === "cuts";
  const [tab, setTab] = useState<Tab>(checking ? "cuts" : "trim");
  /** The motion graphic being looked at, if one is: a new object each time one is tapped, so that it is brought into sight again. */
  const [picked, setPicked] = useState<{ id: string } | null>(null);

  // The newest document, for changes made before the screen has caught up, and the line they wait in so that each is made on the one before.
  const latest = useRef<Edit | null>(null);
  const line = useRef<Promise<void>>(Promise.resolve());
  /** Where to put the player once the next document is drawn. */
  const goTo = useRef<number | null>(null);
  const held = useRef<Held | null>(null);
  const [waiting, setWaiting] = useState<Held | null>(null);
  const hold = (next: Held | null) => {
    held.current = next;
    setWaiting(next);
  };

  const show = useCallback((next: Edit) => {
    latest.current = next;
    setEdit(next);
  }, []);

  const load = useCallback(async () => {
    const opened = await api.open(jobId, clip);
    // The editor works without the picture: a preview that cannot be had is no reason to show nothing.
    setMedia(await api.media(opened).catch(() => NO_MEDIA));
    setProblem(null);
    show(opened);
  }, [api, jobId, clip, show]);
  const start = useCallback(() => void load().catch((error) => setProblem(asProblem(error))), [load]);
  useEffect(start, [start]);

  const opened = edit?.id;
  useEffect(() => {
    if (!opened) return;
    const timer = setInterval(() => void api.media(latest.current!).then(setMedia, () => {}), MEDIA_MS);
    return () => clearInterval(timer);
  }, [api, opened]);

  /** Makes one change now, or keeps it when it cannot be saved. */
  async function run(change: Change) {
    const now = latest.current;
    if (!now) return;
    // Behind one that is held, it waits too: each is made on the one before.
    if (held.current) return hold({ why: held.current.why, changes: [...held.current.changes, change] });
    try {
      const next = await change.work(now);
      if (next) {
        setProblem(null);
        show(next);
      }
    } catch (error) {
      goTo.current = null;
      if (offline(error)) return hold({ why: "offline", changes: [change] });
      if (code(error) !== "stale_edit") throw error;
      // Somebody else changed it: show theirs, and ask what to do with ours.
      try {
        show(await api.get(now.id));
      } catch (lost) {
        if (offline(lost)) return hold({ why: "offline", changes: [change] });
        throw lost;
      }
      hold({ why: "conflict", changes: [change] });
    }
  }

  function queue(work: () => Promise<void>) {
    setSaving((n) => n + 1);
    line.current = line.current
      .then(work)
      .catch((error) => setProblem(asProblem(error)))
      .finally(() => setSaving((n) => n - 1));
  }
  const inTurn = (change: Change) => queue(() => run(change));

  /** The connection may be back: see what the server has now, and send what waited if nothing else came first. */
  const tryAgain = () =>
    queue(async () => {
      const kept = held.current;
      const now = latest.current;
      if (kept?.why !== "offline" || !now) return;
      let newest: Edit;
      try {
        newest = await api.get(now.id);
      } catch (error) {
        if (offline(error)) return;
        hold(null);
        // Gone: what was being started over (the answer was lost), or the clip's files.
        if (code(error) === "not_found") return load();
        throw error;
      }
      // A newer version may be another's, or this very change, saved while its answer was lost: the person looks and says.
      if (newest.rev !== now.rev) {
        show(newest);
        return hold({ why: "conflict", changes: kept.changes });
      }
      hold(null);
      for (const change of kept.changes) await run(change);
    });
  const retry = useRef(tryAgain);
  retry.current = tryAgain;
  useEffect(() => {
    const online = () => retry.current();
    window.addEventListener("online", online);
    return () => window.removeEventListener("online", online);
  }, []);

  function makeMineAgain() {
    const kept = held.current;
    hold(null);
    kept?.changes.filter((change) => change.again).forEach(inTurn);
  }

  /** Makes a change to the document: `make` says it from the document as it is when its turn comes. */
  function change(label: string, make: (doc: EditDoc) => Patch | null) {
    inTurn({
      label,
      again: true,
      work: async (now) => {
        const patch = make(now.doc);
        return patch ? api.patch(now.id, now.rev, patch, label) : null;
      },
    });
  }
  /** Brings cuts back, or says why not when that would make more parts than a video may have. */
  const bringBackCuts = (label: string, ids: string[]) =>
    change(label, (now) => {
      const patch = bringBackAll(now, ids, media?.words);
      const parts = (patch?.video as { order?: string[] } | undefined)?.order?.length ?? 0;
      if (parts > MOST_PARTS) throw new CloudError(400, "bad_edit", `Nothing was brought back: the video would be in more than ${MOST_PARTS} pieces, the most it can have.`, "Bring back another kind of cut first.");
      return patch;
    });
  const undo = () => inTurn({ label: "Undo", again: false, work: async (now) => (now.canUndo ? api.undo(now.id, now.rev) : null) });
  /** Takes back the change that made version `rev`: nothing when something else has been done since. */
  const undoAt = (rev: number) => inTurn({ label: "Undo", again: false, work: async (now) => (now.rev === rev && now.canUndo ? api.undo(now.id, now.rev) : null) });
  const redo = () => inTurn({ label: "Redo", again: false, work: async (now) => (now.canRedo ? api.redo(now.id, now.rev) : null) });

  const rev = edit?.rev;
  const ai = useAi({
    api,
    rev,
    settled: () => settled(),
    // On the version it was made on and on no other, so it is not made again over somebody else's.
    send: async (label: string, suggestion: AiSuggestion) => {
      let saved = false;
      inTurn({
        label,
        again: false,
        work: async (now) => {
          if (now.rev !== suggestion.rev) return null;
          const next = await api.patch(now.id, suggestion.rev, suggestion.patch, label);
          saved = true;
          return next;
        },
      });
      await line.current;
      return saved;
    },
  });
  // While a suggestion is looked at, the screen shows the clip as it would be and nothing else changes it.
  const reviewing = !!ai.preview;

  /** The clip once everything on its way is saved, for what is asked of the server about it. */
  const settled = async () => {
    await line.current;
    if (held.current) throw new CloudError(409, "not_saved", "Your last change is not saved yet.");
    return latest.current!;
  };
  // Words chosen on a version that is gone are not chosen any more.
  useEffect(() => setSelected([]), [rev]);
  const cutChosen = (ids: string[]) =>
    inTurn({
      label: "Cut words",
      again: true,
      work: async (now) => {
        const made = cutWords(now.doc, ids);
        if (!made) return null;
        goTo.current = made.at;
        return api.patch(now.id, now.rev, made.patch, "Cut words");
      },
    });

  // A changed clip is drawn again where the player was, or where the change says to look.
  useEffect(() => {
    if (rev === undefined) return;
    preview.current?.seek(goTo.current === null ? preview.current.time() : goTo.current + leadSeconds(opening.current));
    goTo.current = null;
  }, [rev, reviewing]);

  const doc = reviewing ? ai.preview! : edit?.doc;
  const shown = useRef(doc);
  shown.current = doc;
  const lowered = useMemo(() => (doc ? lowerForPreview(doc, edit?.recipe) : null), [doc, edit?.recipe]);
  const drawn = lowered?.clip ?? null;
  // The player's seconds count the best moment it shows first, when the clip opens with it. Everything on this screen but the picture (the timeline, the
  // words, where a cut or an addition goes) is in the clip's own seconds: this is what lies between them.
  const opening = useRef<ReturnType<typeof leadOfClip>>(null);
  opening.current = useMemo(() => (drawn ? leadOfClip(drawn) : null), [drawn]);
  /** The clip's second of the picture the player shows `player` seconds in: in the best moment, the second it was taken from. */
  const clipAt = useCallback((player: number) => {
    const first = leadSeconds(opening.current);
    if (player >= first) return player - first;
    const source = opening.current!.start + Math.max(0, player);
    const part = shown.current && partsOf(shown.current).find((one) => source >= one.in && source < one.out);
    return part ? part.start + source - part.in : 0;
  }, []);
  /** The places in the clip's motion list that the preview found no room for. */
  const [crowded, setCrowded] = useState<number[]>([]);
  const look = useMemo<StudioLook | null>(
    () =>
      drawn && media
        ? {
            clip: drawn as StudioLook["clip"],
            picture: media.videoUrl ? { file: media.videoUrl, source_start: media.start, playable: true } : null,
            picture_missing: "The video picture is not in this preview yet. The words and the cuts are shown as they will be.",
            fps: doc!.canvas.fps,
            plans: {},
            unplanned: {},
          }
        : null,
    [drawn, media, doc],
  );
  const parts = useMemo(() => (doc ? partsOf(doc) : []), [doc]);
  const files = edit?.files;
  const inserts = useMemo(
    () => ((drawn as { overlays?: (Omit<PreviewInsert, "url"> & { asset: string })[] } | null)?.overlays ?? []).flatMap((one) => (files?.[one.asset] ? [{ ...one, url: files[one.asset]! }] : [])),
    [drawn, files],
  );

  /** Where the player goes to show a graphic: a little into it, once it has come up. */
  const middle = (moment: { start: number; end: number }) => moment.start + Math.min(1, (moment.end - moment.start) / 2);
  function pickMotion(moment: { id: string; start: number; end: number } | null) {
    setPicked(moment && { id: moment.id });
    if (moment) seek(middle(moment));
  }
  /** Puts a graphic over the chosen words, and shows it. Says why not, when it cannot. */
  function addMotion(ids: string[]): string | null {
    const now = latest.current!.doc;
    if (!wordsMotionPatch(now, ids)) {
      return Object.keys(now.motion ?? {}).length >= MOST_MOTION ? `A video can have ${MOST_MOTION} motion graphics. Delete one first.` : "There is already a graphic at those words, or right after them. Change that one instead.";
    }
    change("Add a motion graphic", (doc) => {
      const patch = wordsMotionPatch(doc, ids);
      if (!patch) return null;
      const [id] = Object.keys(patch.motion as object);
      const applied = applyPatch(doc, patch, { reorder: true });
      const made = applied.ok ? motionShown(applied.doc).find((one) => one.id === id) : undefined;
      setPicked({ id: id! });
      if (made) goTo.current = middle(made);
      return patch;
    });
    setSelected([]);
    setTab("motion");
    return null;
  }

  const still = useCallback((into: HTMLCanvasElement) => preview.current?.still(into) ?? false, []);

  /** Where the picture on screen is, in the clip's seconds. */
  const playerAt = () => (preview.current ? clipAt(preview.current.time()) : time);
  const seek = (t: number) => {
    preview.current?.seek(t + leadSeconds(opening.current));
    setTime(preview.current ? playerAt() : t);
  };
  /** The video from its very start, the best moment first: where the words of the first seconds are seen. */
  const seekStart = () => {
    preview.current?.seek(0);
    setTime(playerAt());
  };
  // While it plays the screen follows ten times a second, not at every frame, but never lags into another part than the player's.
  const told = useCallback((player: number) => {
    const t = clipAt(player);
    const now = shown.current;
    setTime((was) => (now && Math.abs(t - was) < 0.1 && partAt(now, t).id === partAt(now, was).id ? was : t));
  }, []);

  // The buttons act on the part the player is in, at the moment it is at. That moment is noted when the button is pressed, and its part is looked for when
  // the change's turn comes: pressed right after another change that is still being saved, it acts on what that change leaves.
  function atPlayer(label: string, make: (now: EditDoc, part: Placed, moment: number, t: number) => Patch | null, then: (part: Placed, t: number) => number) {
    const shown = latest.current?.doc;
    if (!shown) return;
    const moment = momentAt(shown, playerAt());
    inTurn({
      label,
      again: true,
      work: async (now) => {
        const found = partOf(now.doc, moment);
        const patch = found && make(now.doc, found.part, moment, found.t);
        if (!found || !patch) return null;
        goTo.current = then(found.part, found.t);
        return api.patch(now.id, now.rev, patch, label);
      },
    });
  }
  const cut = () => atPlayer("Cut in two", (now, _part, _moment, t) => split(now, t), (_part, t) => t);
  const startHere = () => atPlayer("Start the part here", (now, part, moment) => trim(now, part.id, "in", moment, media?.words), (part) => part.start);
  // (A little before the new end, so that the player stays in the part it was in.)
  const endHere = () => atPlayer("End the part here", (now, part, moment) => trim(now, part.id, "out", moment, media?.words), (part, t) => Math.max(part.start, t - 0.05));
  const deletePart = () => atPlayer("Delete a part", (now, part) => remove(now, part.id), (part) => part.start);

  /** Puts a part in another place, and the player with it. `find` and `where` say which and where from the document as it is when the turn comes. */
  function movePart(find: (now: EditDoc) => string | undefined, where: (index: number) => number) {
    inTurn({
      label: "Move a part",
      again: true,
      work: async (now) => {
        const id = find(now.doc);
        const patch = id ? move(now.doc, id, where(now.doc.video.order.indexOf(id))) : null;
        if (!patch) return null;
        const next = await api.patch(now.id, now.rev, patch, "Move a part");
        goTo.current = partsOf(next.doc).find((part) => part.id === id)!.start;
        return next;
      },
    });
  }
  /** One place earlier (-1) or later (1): the part the player is in. */
  function moveCurrent(by: -1 | 1) {
    const now = latest.current?.doc;
    if (!now) return;
    const moment = momentAt(now, playerAt());
    movePart((doc) => partOf(doc, moment)?.part.id, (index) => index + by);
  }

  useShortcuts("editor", {
    play: () => preview.current?.togglePlay(),
    step: (seconds) => {
      preview.current?.step(seconds);
      setTime(playerAt());
    },
    sound: () => preview.current?.toggleSound(),
    split: reviewing ? undefined : cut,
    startHere: reviewing ? undefined : startHere,
    endHere: reviewing ? undefined : endHere,
    remove: reviewing ? undefined : selected.length ? () => cutChosen(selected) : deletePart,
    undo: reviewing ? undefined : undo,
    redo: reviewing ? undefined : redo,
    help: () => setDialog("keys"),
  });

  async function exportClip() {
    setExporting(true);
    try {
      // Whatever is still being saved is part of what is exported.
      await line.current;
      // Not while something is not saved: the banner or the question on the screen says so.
      if (held.current) return void (setDialog(null), setExporting(false));
      const now = latest.current!;
      const { jobId: made } = await api.render(now.id, now.rev);
      creditsChanged();
      navigate(paths.job(made));
    } catch (error) {
      setProblem(asProblem(error));
      setDialog(null);
      setExporting(false);
      if (code(error) === "stale_edit") await api.get(latest.current!.id).then(show, () => {});
    }
  }

  function startOver() {
    setDialog(null);
    // What the AI was asked or has done is about the version that is thrown away.
    ai.stop();
    inTurn({
      label: "Start over",
      again: false,
      work: async (now) => {
        await api.reset(now.id);
        goTo.current = 0;
        await load();
        return null;
      },
    });
  }

  // The API has editing switched off (`EDITOR_ENABLED`).
  if (!edit && problem?.code === "not_yet") return <NotOpen jobId={jobId} />;

  if (!edit || !doc || !drawn || !look || !media) {
    // (Each of the editor's three pages has a key of its own: one takes another's place, it is not that one moved across the screen.)
    return (
      <div key="opening" className="page wide">
        <PageHeader title="Edit clip" />
        {problem ? (
          <>
            <ErrorNotice problem={problem} />
            <div className="row">
              <Button onClick={start}>Try again</Button>
              <Link to={paths.job(jobId)}>Back to the clips</Link>
            </div>
          </>
        ) : (
          <div className="editor-loading" role="status">
            <div className="skeleton skeleton-picture" />
            <div className="stack">
              <p className="muted">
                <Spinner /> Opening your clip…
              </p>
              <div className="skeleton skeleton-card" />
              <div className="skeleton skeleton-card" />
            </div>
          </div>
        )}
      </div>
    );
  }

  const current = partAt(doc, time);
  const at = parts.findIndex((part) => part.id === current.id);
  const cleaned = cleanedUrl(doc, media);
  const hear = (which: Heard) => {
    setHeard(which);
    preview.current?.listen(which === "after");
  };
  const length = parts[parts.length - 1]!.end;
  const position = `${clock(time)} of ${clock(length)}`;

  const head = (
    <>
      <span className="muted small" role="status">
        {saving ? "Saving…" : waiting ? "Not saved" : "Saved"}
      </span>
      <Button onClick={undo} disabled={!edit.canUndo || reviewing} title="Undo (⌘ Z)">
        Undo
      </Button>
      <Button onClick={redo} disabled={!edit.canRedo || reviewing} title="Redo (⌘ Shift Z)">
        Redo
      </Button>
      <Button variant="primary" aria-label="Export video" onClick={() => setDialog("export")} disabled={!!waiting || reviewing}>
        {phone ? "Export" : "Export video"}
      </Button>
    </>
  );
  const notices = (
    <>
      {problem ? <ErrorNotice problem={problem} /> : null}
      {waiting?.why === "offline" ? (
        <div className="notice row spread" role="alert">
          <span>Cannot reach Clipkit. What you changed last is not saved yet; it is sent when the connection is back.</span>
          <Button onClick={tryAgain}>Try again</Button>
        </div>
      ) : null}
    </>
  );
  const watch = (
    <>
      {/* (On a phone the panel with the suggestion says it, and the picture is too small to write over.) */}
      {reviewing && !phone ? <p className="notice small">Showing the suggestion. Nothing changes until you press Apply.</p> : null}
      <StudioPreview ref={preview} look={look} clip={drawn} videoUrl={media.videoUrl} frameHeight={doc.canvas.height} behind={null} startPaused onTime={told} onCrowded={setCrowded} inserts={inserts} voice={cleaned ? { url: cleaned, on: heard === "after" } : null} />
    </>
  );
  const words = (
    <div className="stack">
      <h2>Transcript</h2>
      <Transcript
        doc={doc}
        parts={parts}
        time={time}
        selected={selected}
        onSelect={setSelected}
        onSeek={seek}
        onFix={(id, text) => change("Change a word", (now) => setWord(now, id, text))}
        onHide={(ids, hidden) => change(hidden ? "Hide words" : "Show words", (now) => hideWords(now, ids, hidden))}
        onHighlight={(ids, on) => change(on ? "Highlight words" : "Take the highlight off", (now) => highlight(now, ids, on))}
        onCut={cutChosen}
        onMotion={edit.motion ? addMotion : undefined}
        touch={phone}
      />
    </div>
  );
  /** The graphics marked on the bar: one that is not drawn (switched off, or no room for it) is marked as such. */
  const unseen = crowded.flatMap((place) => lowered?.motion[place] ?? []);
  const marks = edit.motion ? motionShown(doc).map(({ id, moment, start, end }) => ({ id, start, end, says: motionSays(moment), off: !!doc.motionOff || unseen.includes(id) })) : [];
  const trimming = (
    <div className="stack">
      {/* (A phone's panel is low: the tab already says what this is, and the time goes beside the zoom buttons.) */}
      {phone ? null : (
        <div className="row spread">
          <h2>Cut and trim</h2>
          <span className="muted small">{position}</span>
        </div>
      )}
      <Timeline
        parts={parts}
        time={time}
        current={current.id}
        label={phone ? <span>{position}</span> : undefined}
        marks={marks}
        picked={picked?.id}
        onMark={(mark) => {
          pickMotion(mark);
          setTab("motion");
        }}
        onSeek={seek}
        onTrim={(id, edge, to) => change(edge === "in" ? "Move a start" : "Move an end", (now) => trim(now, id, edge, to, media.words))}
        onMove={(id, to) => movePart(() => id, () => to)}
      />
      <div className="row editor-tools">
        <Button onClick={cut} title="S">
          Cut in two here
        </Button>
        <Button onClick={startHere} title="I">
          Start part here
        </Button>
        <Button onClick={endHere} title="O">
          End part here
        </Button>
        <Button onClick={() => moveCurrent(-1)} disabled={at <= 0} title="Alt ← on a part">
          Move earlier
        </Button>
        <Button onClick={() => moveCurrent(1)} disabled={at >= parts.length - 1} title="Alt → on a part">
          Move later
        </Button>
        <Button variant="danger" onClick={deletePart} disabled={parts.length < 2} title="Delete">
          Delete part
        </Button>
      </div>
      <p className="muted small">
        {phone
          ? "The buttons act on the part the player is in. Drag its ends to trim it. Hold a part, then drag, to move it. Two fingers zoom."
          : "These act on the part the player is in. Drag the ends of a part to make it longer or shorter, or drag the part itself to move it."}
      </p>
    </div>
  );
  const cutList = Object.keys(doc.cuts ?? {}).length ? (
    <div className="stack">
      <h2>What was cut</h2>
      <CutList
        doc={doc}
        media={media}
        busy={saving > 0}
        onSeek={seek}
        onListen={(t) => {
          preview.current?.pause();
          seek(t);
        }}
        onStrength={(strength) => change("How much to cut", (now) => setStrength(now, strength))}
        onBack={(id) => bringBackCuts("Bring back a cut", [id])}
        onBackAll={(ids) => bringBackCuts("Bring back cuts", ids)}
        onAgain={(id) => change("Cut again", (now) => cutAgain(now, id))}
      />
    </div>
  ) : null;
  const looks = (
    <div className="stack">
      <h2>Captions and title</h2>
      <p className="muted small">The words on the video, and the title at the top.</p>
      <div className="row spread">
        <span>Show captions</span>
        <Switch label="Show captions" checked={!doc.captions.off} onChange={(on) => change("Captions on or off", (now) => (!now.captions.off === on ? null : { captions: { off: on ? null : true } }))} />
      </div>
      <label className="labelled">
        <span>Caption style</span>
        <select
          className="field"
          value={doc.captions.style}
          onChange={(event) => {
            const style = event.target.value;
            change("Caption style", (now) => (now.captions.style === style ? null : { captions: { style } }));
          }}
        >
          {[...new Set([doc.captions.style, ...captionStyleNames()])].map((name) => (
            <option key={name} value={name}>
              {styleTitle(name)}
            </option>
          ))}
        </select>
      </label>
      <label className="labelled">
        <span>Title (leave empty for none)</span>
        <TitleBox key={doc.title?.lines.join("\n") ?? ""} lines={doc.title?.lines ?? []} onSave={(text) => change("Title", (now) => setTitle(now, text))} />
      </label>
      {/* (The hooks panel has the field where the server offers hooks: only the switch is here then.) */}
      {doc.motionStyle?.look === "clean" || (!api.hooks && doc.texts?.[HOOK_TEXT]) ? <OpeningWords doc={doc} field={!api.hooks} switched={switched} onChange={change} /> : null}
      {doc.motionStyle?.look === "clean" ? <Punches doc={doc} time={time} length={length} switched={switched} onChange={change} onSeek={seek} /> : null}
    </div>
  );
  const colour = <LookBox doc={doc} time={time} length={length} still={still} onChange={change} onSeek={seek} />;
  const logo = brand ? <LogoBox api={brand} doc={edit.doc} inert={reviewing} onPut={(place) => inTurn({ label: "Logo", again: true, work: (now) => api.addLogo(now.id, now.rev, place) })} onRemove={() => change("Take the logo off", (now) => removeOverlayPatch(now, "brand_logo"))} /> : null;
  const voice = <VoiceBox doc={doc} media={media} heard={heard} onHear={hear} onChange={change} inert={reviewing} />;
  const motion = edit.motion ? <MotionBox doc={doc} crowded={unseen} picked={picked} onPick={pickMotion} onChange={change} onSuggest={api.aiEdit ? () => void ai.ask(SUGGEST_MOTION) : undefined} inert={reviewing} /> : null;
  const templates = brand ? <TemplateBox api={brand} doc={edit.doc} inert={reviewing} onApply={change} /> : null;
  const broll = api.broll ? (
    <BrollBox
      api={api.broll}
      edit={edit}
      at={wordAt(edit.doc, time)}
      inert={reviewing}
      settled={settled}
      onRun={(label, work) => inTurn({ label, again: false, work })}
      onRemove={(id) => change("Take b-roll off", (now) => removeOverlayPatch(now, id))}
      onSeek={seek}
    />
  ) : null;
  const hooks = api.hooks ? <HooksBox key={edit.id} api={api.hooks} edit={edit} inert={reviewing} settled={settled} onChange={change} onSeek={seekStart} /> : null;
  const asking = api.aiEdit ? <AiBox state={ai.state} editId={edit.id} rev={edit.rev} onAsk={(said) => void ai.ask(said)} onStop={ai.stop} onApply={() => void ai.apply()} onDiscard={ai.discard} onUndo={undoAt} /> : null;
  const startAgain = (
    <Button variant="plain" disabled={reviewing} onClick={() => setDialog("reset")}>
      Start over
    </Button>
  );

  const dialogs = (
    <>
      {waiting?.why === "conflict" ? (
        <Dialog title="This clip was changed somewhere else" onClose={() => hold(null)}>
          <p>The newer version is shown. Not saved: {waiting.changes.map((change) => change.label).join(", ")}.</p>
          <div className="dialog-actions">
            <Button onClick={() => hold(null)}>Keep the newer version</Button>
            {waiting.changes.some((change) => change.again) ? (
              <Button variant="primary" onClick={makeMineAgain}>
                Make my change again
              </Button>
            ) : null}
          </div>
        </Dialog>
      ) : null}
      {dialog === "export" ? (
        <Dialog title="Export this clip?" onClose={() => setDialog(null)}>
          <p>It is made into a new video with your changes. The clip you have now stays as it is.</p>
          <div className="dialog-actions">
            <Button onClick={() => setDialog(null)}>Keep editing</Button>
            <Button variant="primary" busy={exporting} onClick={() => void exportClip()}>
              Export
            </Button>
          </div>
        </Dialog>
      ) : null}
      {dialog === "reset" ? (
        <Dialog title="Start over?" onClose={() => setDialog(null)}>
          <p>All your changes to this clip are thrown away. This cannot be undone.</p>
          <div className="dialog-actions">
            <Button onClick={() => setDialog(null)}>Keep my changes</Button>
            <Button variant="danger" onClick={startOver}>
              Start over
            </Button>
          </div>
        </Dialog>
      ) : null}
      {dialog === "keys" ? <ShortcutsDialog screen="editor" onClose={() => setDialog(null)} /> : null}
    </>
  );

  if (phone) {
    const tabs: [Tab, string, ReactNode][] = [
      ["trim", "Trim", trimming],
      ["words", "Words", words],
      ...(motion ? ([["motion", "Motion", motion]] as [Tab, string, ReactNode][]) : []),
      ["cuts", "Cuts", cutList ?? <p className="muted">Nothing has been cut out of the talk.</p>],
      ["style", "Style", <div className="stack sheet-sections">{looks}{colour}{voice}{logo}{templates}<div>{startAgain}</div></div>],
      ...(broll ? ([["broll", "B-roll", broll]] as [Tab, string, ReactNode][]) : []),
      ...(hooks ? ([["hooks", "Hooks", hooks]] as [Tab, string, ReactNode][]) : []),
      ...(asking ? ([["ai", "Ask AI", asking]] as [Tab, string, ReactNode][]) : []),
    ];
    return (
      <div key="phone" className="editor editor-phone">
        <div className="phone-head">
          <Link className="btn" to={paths.job(jobId)} aria-label="Back to the clips">
            ‹
          </Link>
          <h1>Edit clip {clip}</h1>
          {head}
        </div>
        {notices}
        <div className="phone-watch" style={{ "--aspect": 1080 / doc.canvas.height } as CSSProperties}>
          {watch}
        </div>
        <PhonePanel tabs={tabs} tab={tab} setTab={setTab} still={reviewing} asking={ai.state.at === "working"} startTall={checking} />
        {dialogs}
      </div>
    );
  }

  return (
    <div key="desk" className="page wide editor">
      <div className="editor-head">
        <div>
          <Link to={paths.job(jobId)}>Back to the clips</Link>
          <h1>Edit clip {clip}</h1>
        </div>
        <div className="row">{head}</div>
      </div>
      {notices}
      <div className="editor-columns">
        <div className="editor-watch">{watch}</div>
        <div className="stack editor-work">
          {checking && cutList ? <Card inert={reviewing}>{cutList}</Card> : null}
          <Card inert={reviewing}>{words}</Card>
          <Card inert={reviewing}>{trimming}</Card>
          {motion}
          {!checking && cutList ? <Card inert={reviewing}>{cutList}</Card> : null}
          <Card inert={reviewing}>{looks}</Card>
          <Card inert={reviewing}>{colour}</Card>
          {voice}
          {logo}
          {templates}
          {broll}
          {hooks}
          {asking}
          <div className="row spread">
            {startAgain}
            <ShortcutsLink onClick={() => setDialog("keys")} />
          </div>
        </div>
      </div>
      {dialogs}
    </div>
  );
}

function NotOpen({ jobId }: { jobId: string }) {
  return (
    <div className="page">
      <PageHeader title="Editing is not open yet">You can download your clips from their page.</PageHeader>
      <Link to={paths.job(jobId)}>Back to the clips</Link>
    </div>
  );
}

export function EditorPage() {
  const { jobId = "", clip = "" } = useParams();
  const { edits } = useServices();
  const n = Number(clip);
  if (!edits || !Number.isInteger(n) || n < 1) return <NotOpen jobId={jobId} />;
  // Another clip is another editor, with nothing kept from this one.
  return <Editor key={`${jobId}/${n}`} api={edits} jobId={jobId} clip={n} />;
}
