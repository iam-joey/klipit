// B-roll: footage laid over the clip. Have it found, search for it, or add one's own; put it in at a word, swap it, take it off. Nothing here changes the
// clip by itself: each change goes in the editor's line, and what was found is shown first and applied only on Apply.

import { isBroll, layout, range, type EditDoc } from "@editdoc/index.ts";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { CloudError } from "../../bridge/cloudApi";
import { Button, Card, Spinner, Switch } from "../../ui";
import { creditsChanged } from "../credits";
import type { BrollApi, BrollClip, BrollFootage, BrollResult, BrollSuggestion, Edit } from "./edits";
import { clock } from "./model";

/** The largest video of one's own, as the server takes it. */
const MOST_UPLOAD = 80 * 1024 * 1024;
const NAMES: Record<string, string> = { pexels: "Pexels", pixabay: "Pixabay", upload: "Yours" };

const said = (error: unknown) => (error instanceof CloudError ? [error.message, error.fix].filter(Boolean).join(" ") : "That did not work. Try again.");

/** The b-roll inserts of a clip, in the order they play; one whose words were cut out is not among them. */
export function inserted(doc: EditDoc): { id: string; asset: string; start: number; end: number }[] {
  const lay = layout(doc, { frames: false });
  return Object.entries(doc.overlays ?? {})
    .flatMap(([id, overlay]) => {
      const on = isBroll(overlay) ? range(lay, overlay.from, overlay.to) : null;
      return on ? [{ id, asset: overlay.asset, start: on.start, end: on.end }] : [];
    })
    .sort((a, b) => a.start - b.start);
}

/** Who made a stock video, with the link its service asks for. */
function Credit({ credit }: { credit: { source: string; author: string; page: string } }) {
  const name = NAMES[credit.source] ?? credit.source;
  const text = credit.author ? `Video by ${credit.author} on ${name}` : `Video from ${name}`;
  return (
    <span className="muted small">
      {credit.page ? (
        <a href={credit.page} target="_blank" rel="noreferrer">
          {text}
        </a>
      ) : (
        text
      )}
    </span>
  );
}

function Tile({ footage, label, onUse, disabled }: { footage: BrollFootage; label?: string; onUse?: () => void; disabled?: boolean }) {
  const play = (video: HTMLVideoElement) => void video.play()?.catch(() => {});
  const name = NAMES[footage.source] ?? footage.source;
  return (
    <div className="broll-tile">
      {/* `#t`: Safari shows a black box until the video is somewhere. */}
      <video src={`${footage.previewUrl}#t=0.1`} muted loop playsInline preload="metadata" onMouseEnter={(event) => play(event.currentTarget)} onMouseLeave={(event) => event.currentTarget.pause()} onClick={(event) => (event.currentTarget.paused ? play(event.currentTarget) : event.currentTarget.pause())} />
      <span className="muted small">
        {footage.page ? (
          <a href={footage.page} target="_blank" rel="noreferrer">
            {footage.author ? `${footage.author}, ${name}` : name}
          </a>
        ) : (
          name
        )}
      </span>
      {onUse ? (
        <Button type="button" disabled={disabled} onClick={onUse}>
          {label}
        </Button>
      ) : null}
    </div>
  );
}

/** Tiles to come. */
function Loading() {
  return (
    <div className="broll-grid" aria-hidden>
      {[1, 2, 3].map((n) => (
        <div key={n} className="skeleton broll-skeleton" />
      ))}
    </div>
  );
}

type Finding = { at: "idle"; fault?: string } | { at: "working" } | { at: "found"; suggestion: BrollSuggestion };

export function BrollBox({
  api,
  edit,
  at,
  inert,
  settled,
  onRun,
  onRemove,
  onSeek,
}: {
  api: BrollApi;
  edit: Edit;
  /** Where footage added now goes: a second of the video, and the word said there. */
  at: { t: number; word: string | null };
  inert: boolean;
  /** The clip once everything on its way is saved. */
  settled: () => Promise<Edit>;
  /** Makes a change that answers with the clip, in its turn. */
  onRun: (label: string, work: (now: Edit) => Promise<Edit>) => void;
  onRemove: (overlay: string) => void;
  onSeek: (t: number) => void;
}) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<{ query: string; found: BrollResult[] } | null>(null);
  /** null until the list has come. */
  const [clips, setClips] = useState<BrollClip[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [fault, setFault] = useState("");
  const [corner, setCorner] = useState(false);
  /** The insert whose footage the next choice replaces. */
  const [swap, setSwap] = useState<string | null>(null);
  const [finding, setFinding] = useState<Finding>({ at: "idle" });
  const control = useRef<AbortController | null>(null);
  const inserts = inserted(edit.doc);
  const swapping = inserts.some((one) => one.id === swap) ? swap : null;

  useEffect(() => {
    void api.clips().then(setClips, () => setClips([]));
    // Leaving the editor stops a search for footage: its answer would have nowhere to be shown.
    return () => control.current?.abort();
  }, [api]);

  async function work(what: () => Promise<void>) {
    setBusy(true);
    setFault("");
    try {
      await what();
    } catch (error) {
      setFault(said(error));
    } finally {
      setBusy(false);
    }
  }

  /** Puts footage where it was asked for when the button was pressed, once it is the person's own. */
  function use(get: () => Promise<BrollClip>) {
    const where = swapping ? { overlay: swapping } : { at: at.t, corner };
    void work(async () => {
      const clip = await get();
      setClips((had) => [clip, ...(had ?? []).filter((one) => one.asset !== clip.asset)]);
      setSwap(null);
      onRun(swapping ? "Swap b-roll" : "Add b-roll", (now) => api.insert(now.id, now.rev, { asset: clip.asset, ...where }));
    });
  }

  function search(event: FormEvent) {
    event.preventDefault();
    const asked = query.trim();
    if (asked) void work(async () => setResults({ query: asked, found: await api.search(asked) }));
  }

  function upload(file: File | undefined) {
    if (!file) return;
    if (file.size > MOST_UPLOAD) return setFault("That video is larger than 80 MB.");
    void work(async () => {
      const clip = await api.upload(file);
      setClips((had) => [clip, ...(had ?? [])]);
    });
  }

  async function find() {
    const stop = (control.current = new AbortController());
    setFinding({ at: "working" });
    try {
      const before = await settled();
      const suggestion = await api.find(before.id, stop.signal);
      if (!stop.signal.aborted) setFinding({ at: "found", suggestion });
    } catch (error) {
      if (!stop.signal.aborted) setFinding({ at: "idle", fault: said(error) });
    } finally {
      creditsChanged();
    }
  }

  // What was found is for the version it was found on.
  const outdated = finding.at === "found" && finding.suggestion.rev !== edit.rev;
  const found = finding.at === "found" && !outdated ? finding.suggestion : null;
  const drop = (suggestion: BrollSuggestion) => {
    void api.discard(edit.id, suggestion.jobId).catch(() => {});
    setFinding({ at: "idle" });
  };
  const place = swapping ? "Use this one" : "Add to video";

  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>B-roll</h2>
        <p className="muted small">Short videos shown on top while the person keeps talking.</p>
        {finding.at === "working" ? (
          <div className="row spread">
            <span className="row" role="status">
              <Spinner /> Looking for footage…
            </span>
            <Button
              type="button"
              onClick={() => {
                control.current?.abort();
                setFinding({ at: "idle" });
              }}
            >
              Stop
            </Button>
          </div>
        ) : found ? (
          <div className="notice stack" role="status">
            <span>{found.summary}</span>
            <div className="broll-grid">
              {found.clips.map((clip) => (
                <Tile key={clip.asset} footage={clip} />
              ))}
            </div>
            <div className="row">
              {found.clips.length ? (
                <Button
                  type="button"
                  variant="primary"
                  onClick={() => {
                    setFinding({ at: "idle" });
                    onRun("Add found b-roll", (now) => api.accept(now.id, found.jobId, found.rev));
                  }}
                >
                  Apply
                </Button>
              ) : null}
              <Button type="button" onClick={() => drop(found)}>
                {found.clips.length ? "Discard" : "Close"}
              </Button>
            </div>
          </div>
        ) : (
          <div className="row">
            <Button type="button" variant="primary" onClick={() => void find()}>
              Find b-roll for me
            </Button>
          </div>
        )}
        {outdated ? <p role="alert">The clip changed while the footage was looked for. Find it again.</p> : null}
        {finding.at === "idle" && finding.fault ? <p role="alert">{finding.fault}</p> : null}

        {inserts.length ? (
          <ul className="stack broll-list" aria-label="B-roll in this clip">
            {inserts.map((one) => (
              <li key={one.id} className="row spread wrap">
                <span className="row wrap">
                  <Button type="button" variant="plain" onClick={() => onSeek(one.start)}>
                    {clock(one.start)} to {clock(one.end)}
                  </Button>
                  {edit.credits?.[one.asset] ? <Credit credit={edit.credits[one.asset]!} /> : null}
                </span>
                <span className="row">
                  <Button type="button" aria-pressed={swapping === one.id} onClick={() => setSwap(swapping === one.id ? null : one.id)}>
                    Change footage
                  </Button>
                  <Button type="button" variant="danger" onClick={() => onRemove(one.id)}>
                    Remove
                  </Button>
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="small">No b-roll in this video yet.</p>
        )}

        <p className="muted small">
          {swapping ? "Choose the footage to show instead." : at.word ? `New footage starts at “${at.word}”, where the player is.` : "New footage starts where the player is."}
        </p>
        <div className="row spread">
          <span>Small, in the corner</span>
          <Switch label="Small, in the corner" checked={corner} onChange={setCorner} />
        </div>
        <form className="row" onSubmit={search}>
          <input className="field" type="search" aria-label="Search footage" placeholder="For example: city at night" maxLength={50} value={query} onChange={(event) => setQuery(event.target.value)} />
          <Button type="submit" disabled={busy || !query.trim()}>
            Search
          </Button>
        </form>
        {busy ? (
          <>
            <span className="row" role="status">
              <Spinner /> One moment…
            </span>
            {results ? null : <Loading />}
          </>
        ) : null}
        {fault ? <p role="alert">{fault}</p> : null}
        {results ? (
          results.found.length ? (
            <div className="broll-grid" aria-label="Search results" role="group">
              {results.found.map((result) => (
                <Tile key={`${result.source} ${result.id}`} footage={result} label={place} disabled={busy} onUse={() => use(() => api.add(result, results.query))} />
              ))}
            </div>
          ) : (
            <p className="muted small">Nothing was found. Try other words.</p>
          )
        ) : null}
        <label className="labelled">
          <span>Add your own video (MP4 or MOV, at most 80 MB)</span>
          <input
            type="file"
            accept="video/mp4,video/quicktime"
            disabled={busy}
            onChange={(event) => {
              upload(event.target.files?.[0]);
              event.target.value = "";
            }}
          />
        </label>
        {clips === null ? <Loading /> : clips.length ? (
          <>
            <h3>Your footage</h3>
            <div className="broll-grid" aria-label="Your footage" role="group">
              {clips.map((clip) => (
                <Tile key={clip.asset} footage={clip} label={place} disabled={busy} onUse={() => use(async () => clip)} />
              ))}
            </div>
          </>
        ) : null}
        <p className="muted small">
          Stock footage from{" "}
          <a href="https://pixabay.com" target="_blank" rel="noreferrer">
            Pixabay
          </a>{" "}
          and{" "}
          <a href="https://www.pexels.com" target="_blank" rel="noreferrer">
            Pexels
          </a>
          . It may show people, brands or places: you answer for how your video uses it.
        </p>
      </div>
    </Card>
  );
}
