// The editor of one finished clip: the picture as it will be, the clip as a bar of parts to cut and trim, the words, and how the captions look.
// Every change is a patch to the clip's document, sent with the rev it was made on; Undo and Redo are the server's. Only Export makes a video.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import type { EditDoc, Patch, Placed } from "@editdoc/index.ts";
import { CloudError } from "../../bridge/cloudApi";
import type { Problem, StudioLook } from "../../bridge/types";
import { useShortcuts } from "../../lib/shortcuts";
import { captionStyleNames } from "../../screens/studio/captionsKit";
import { StudioPreview, type PreviewHandle } from "../../screens/studio/Preview";
import { Button, Card, ErrorNotice, PageHeader, Spinner, Switch } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { ShortcutsDialog, ShortcutsLink } from "../../ui/Shortcuts";
import { creditsChanged } from "../credits";
import { paths } from "../paths";
import { useServices } from "../services";
import { AiBox } from "./AiBox";
import type { Edit, EditMedia, EditsApi } from "./edits";
import { clock, momentAt, partAt, partOf, parts as partsOf, previewClip, remove, setTitle, setWord, split, trim } from "./model";
import { Timeline } from "./Timeline";
import { Words } from "./Words";
import { useMediaQuery } from "./useMediaQuery";
import "./editor.css";

const asProblem = (error: unknown): Problem =>
  error instanceof CloudError
    ? { code: error.code, message: error.message, fix: error.fix, subject: null, detail: error.detail }
    : { code: "editor", message: "That did not work.", fix: "Reload the page and try again.", subject: null, detail: null };

/** A screen this narrow is a phone. */
const PHONE = "(max-width: 640px)";

/** A style's name as a person reads it: "giant_caps" is "Giant caps". */
const styleTitle = (name: string) => `${name.slice(0, 1).toUpperCase()}${name.slice(1).replace(/_/g, " ")}`;

function TitleBox({ lines, onSave }: { lines: string[]; onSave: (text: string) => void }) {
  const [text, setText] = useState(lines.join("\n"));
  return <textarea className="field" rows={2} aria-label="Title" placeholder="No title" maxLength={200} value={text} onChange={(event) => setText(event.target.value)} onBlur={() => onSave(text)} />;
}

function Editor({ api, jobId, clip }: { api: EditsApi; jobId: string; clip: number }) {
  const navigate = useNavigate();
  const [edit, setEdit] = useState<Edit | null>(null);
  const [media, setMedia] = useState<EditMedia | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [saving, setSaving] = useState(0);
  const [time, setTime] = useState(0);
  const [dialog, setDialog] = useState<"export" | "reset" | "keys" | null>(null);
  const [exporting, setExporting] = useState(false);
  const preview = useRef<PreviewHandle>(null);
  // A phone trims and fixes caption words; the rest is for a bigger screen.
  const phone = useMediaQuery(PHONE);

  // The newest document, for changes made before the screen has caught up, and the line they wait in so that each is made on the one before.
  const latest = useRef<Edit | null>(null);
  const line = useRef<Promise<void>>(Promise.resolve());
  /** Where to put the player once the next document is drawn. */
  const goTo = useRef<number | null>(null);

  const show = useCallback((next: Edit) => {
    latest.current = next;
    setEdit(next);
  }, []);

  const load = useCallback(async () => {
    const opened = await api.open(jobId, clip);
    setMedia(await api.media(opened));
    show(opened);
  }, [api, jobId, clip, show]);
  useEffect(() => void load().catch((error) => setProblem(asProblem(error))), [load]);

  function inTurn(work: (now: Edit) => Promise<Edit | null>) {
    setSaving((n) => n + 1);
    line.current = line.current
      .then(async () => {
        const now = latest.current;
        if (!now) return;
        const next = await work(now);
        if (next) {
          setProblem(null);
          show(next);
        }
      })
      .catch(async (error) => {
        setProblem(asProblem(error));
        goTo.current = null;
        // Somebody else changed it: show theirs, and the person does again what they meant.
        if (error instanceof CloudError && error.code === "stale_edit" && latest.current) show(await api.get(latest.current.id));
      })
      .catch((error) => setProblem(asProblem(error)))
      .finally(() => setSaving((n) => n - 1));
  }

  /** Makes a change to the document: `make` says it from the document as it is when its turn comes. */
  function change(label: string, make: (doc: EditDoc) => Patch | null) {
    inTurn(async (now) => {
      const patch = make(now.doc);
      return patch ? api.patch(now.id, now.rev, patch, label) : null;
    });
  }
  const undo = () => inTurn(async (now) => (now.canUndo ? api.undo(now.id, now.rev) : null));
  const redo = () => inTurn(async (now) => (now.canRedo ? api.redo(now.id, now.rev) : null));

  // A changed clip is drawn again where the player was, or where the change says to look.
  const rev = edit?.rev;
  useEffect(() => {
    if (rev === undefined) return;
    preview.current?.seek(goTo.current ?? preview.current.time());
    goTo.current = null;
  }, [rev]);

  const doc = edit?.doc;
  const drawn = useMemo(() => (doc ? previewClip(doc) : null), [doc]);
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

  const seek = (t: number) => {
    preview.current?.seek(t);
    setTime(preview.current?.time() ?? t);
  };
  // While it plays the screen follows ten times a second, not at every frame, but never lags into another part than the player's.
  const told = useCallback((t: number) => {
    const now = latest.current?.doc;
    setTime((was) => (now && Math.abs(t - was) < 0.1 && partAt(now, t).id === partAt(now, was).id ? was : t));
  }, []);

  // The buttons act on the part the player is in, at the moment it is at. That moment is noted when the button is pressed, and its part is looked for when
  // the change's turn comes: pressed right after another change that is still being saved, it acts on what that change leaves.
  function atPlayer(label: string, make: (now: EditDoc, part: Placed, moment: number, t: number) => Patch | null, then: (part: Placed, t: number) => number) {
    const shown = latest.current?.doc;
    if (!shown) return;
    const moment = momentAt(shown, preview.current?.time() ?? time);
    inTurn(async (now) => {
      const found = partOf(now.doc, moment);
      const patch = found && make(now.doc, found.part, moment, found.t);
      if (!found || !patch) return null;
      goTo.current = then(found.part, found.t);
      return api.patch(now.id, now.rev, patch, label);
    });
  }
  const cut = () => atPlayer("Cut in two", (now, _part, _moment, t) => split(now, t), (_part, t) => t);
  const startHere = () => atPlayer("Start the part here", (now, part, moment) => trim(now, part.id, "in", moment, media?.words), (part) => part.start);
  // (A little before the new end, so that the player stays in the part it was in.)
  const endHere = () => atPlayer("End the part here", (now, part, moment) => trim(now, part.id, "out", moment, media?.words), (part, t) => Math.max(part.start, t - 0.05));
  const deletePart = () => atPlayer("Delete a part", (now, part) => remove(now, part.id), (part) => part.start);

  useShortcuts("editor", {
    play: () => preview.current?.togglePlay(),
    step: (seconds) => {
      preview.current?.step(seconds);
      setTime(preview.current?.time() ?? 0);
    },
    sound: () => preview.current?.toggleSound(),
    split: phone ? undefined : cut,
    startHere,
    endHere,
    remove: phone ? undefined : deletePart,
    undo,
    redo,
    help: () => setDialog("keys"),
  });

  async function exportClip() {
    setExporting(true);
    try {
      // Whatever is still being saved is part of what is exported.
      await line.current;
      const now = latest.current!;
      const { jobId: made } = await api.render(now.id, now.rev);
      creditsChanged();
      navigate(paths.job(made));
    } catch (error) {
      setProblem(asProblem(error));
      setDialog(null);
      setExporting(false);
    }
  }

  function startOver() {
    setDialog(null);
    inTurn(async (now) => {
      await api.reset(now.id);
      goTo.current = 0;
      await load();
      return null;
    });
  }

  if (!edit || !drawn || !look || !media) {
    return (
      <div className="page wide">
        <PageHeader title="Edit clip" />
        {problem ? (
          <>
            <ErrorNotice problem={problem} />
            <Link to={paths.job(jobId)}>Back to the clips</Link>
          </>
        ) : (
          <Spinner />
        )}
      </div>
    );
  }

  const current = partAt(edit.doc, time);
  const length = parts[parts.length - 1]!.end;
  return (
    <div className="page wide editor">
      <div className="editor-head">
        <div>
          <Link to={paths.job(jobId)}>Back to the clips</Link>
          <h1>Edit clip {clip}</h1>
        </div>
        <div className="row">
          <span className="muted small" role="status">
            {saving ? "Saving…" : "Saved"}
          </span>
          <Button onClick={undo} disabled={!edit.canUndo} title="Undo (⌘ Z)">
            Undo
          </Button>
          <Button onClick={redo} disabled={!edit.canRedo} title="Redo (⌘ Shift Z)">
            Redo
          </Button>
          <Button variant="primary" onClick={() => setDialog("export")}>
            Export video
          </Button>
        </div>
      </div>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <div className="editor-columns">
        <div className="editor-watch">
          <StudioPreview ref={preview} look={look} clip={drawn} videoUrl={media.videoUrl} frameHeight={edit.doc.canvas.height} behind={null} startPaused onTime={told} />
        </div>
        <div className="stack editor-work">
          <Card>
            <div className="stack">
              <div className="row spread">
                <h2>Cut and trim</h2>
                <span className="muted small">
                  {clock(time)} of {clock(length)}
                </span>
              </div>
              <Timeline parts={parts} time={time} current={current.id} onSeek={seek} onTrim={(id, edge, to) => change(edge === "in" ? "Move a start" : "Move an end", (now) => trim(now, id, edge, to, media.words))} />
              <div className="row editor-tools">
                {phone ? null : (
                  <Button onClick={cut} title="S">
                    Cut in two here
                  </Button>
                )}
                <Button onClick={startHere} title="I">
                  Start part here
                </Button>
                <Button onClick={endHere} title="O">
                  End part here
                </Button>
                {phone ? null : (
                  <Button variant="danger" onClick={deletePart} disabled={parts.length < 2} title="Delete">
                    Delete part
                  </Button>
                )}
              </div>
              <p className="muted small">These act on the part the player is in. Drag the ends of a part to make it longer or shorter.</p>
            </div>
          </Card>
          {phone ? null : (
            <Card>
              <div className="stack">
                <h2>Captions and title</h2>
                <div className="row spread">
                  <span>Show captions</span>
                  <Switch label="Show captions" checked={!edit.doc.captions.off} onChange={(on) => change("Captions on or off", (now) => (!now.captions.off === on ? null : { captions: { off: on ? null : true } }))} />
                </div>
                <label className="labelled">
                  <span>Caption style</span>
                  <select className="field" value={edit.doc.captions.style} onChange={(event) => {
                    const style = event.target.value;
                    change("Caption style", (now) => (now.captions.style === style ? null : { captions: { style } }));
                  }}>
                    {[...new Set([edit.doc.captions.style, ...captionStyleNames()])].map((name) => (
                      <option key={name} value={name}>
                        {styleTitle(name)}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="labelled">
                  <span>Title</span>
                  <TitleBox key={edit.doc.title?.lines.join("\n") ?? ""} lines={edit.doc.title?.lines ?? []} onSave={(text) => change("Title", (now) => setTitle(now, text))} />
                </label>
              </div>
            </Card>
          )}
          <Card>
            <div className="stack">
              <h2>Words</h2>
              <p className="muted small">{phone ? "Tap" : "Click"} a word to fix its spelling or take it out of the captions.</p>
              <Words doc={edit.doc} parts={parts} time={time} onSeek={seek} onChange={(id, text) => change("Change a word", (now) => setWord(now, id, text))} />
            </div>
          </Card>
          {phone ? (
            <p className="muted small">On a phone you can trim the clip and fix caption words. Open it on a bigger screen for the rest.</p>
          ) : (
            <>
              {api.aiEdit ? (
                <AiBox
                  rev={edit.rev}
                  ask={(instruction) => api.aiEdit!(edit.id, instruction)}
                  settled={async () => {
                    await line.current;
                    return latest.current!.rev;
                  }}
                  onApply={(label, patch) => change(label, () => patch)}
                  onUndo={undo}
                />
              ) : null}
              <div className="row spread">
                <Button variant="plain" onClick={() => setDialog("reset")}>
                  Start over
                </Button>
                <ShortcutsLink onClick={() => setDialog("keys")} />
              </div>
            </>
          )}
        </div>
      </div>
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
    </div>
  );
}

export function EditorPage() {
  const { jobId = "", clip = "" } = useParams();
  const { edits } = useServices();
  const n = Number(clip);
  if (!edits || !Number.isInteger(n) || n < 1) {
    return (
      <div className="page">
        <PageHeader title="Editing is not open yet">You can download your clips from their page.</PageHeader>
        <Link to={paths.job(jobId)}>Back to the clips</Link>
      </div>
    );
  }
  // Another clip is another editor, with nothing kept from this one.
  return <Editor key={`${jobId}/${n}`} api={edits} jobId={jobId} clip={n} />;
}
