// What is said, part by part, and the way to cut by it. A click on a word goes to it and chooses it; Shift-click (or dragging, or "Select several")
// chooses a run of words. What is chosen can be cut out of the video or hidden from the captions, and one word can be given its right spelling in place.

import type { EditDoc, Placed, Word } from "@editdoc/index.ts";
import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Button } from "../../ui";
import { cutWords } from "./cuts";
import { highlighted, sections as sectionsOf } from "./model";

export function Transcript({
  doc,
  parts,
  time,
  selected,
  onSelect,
  onSeek,
  onFix,
  onHide,
  onHighlight,
  onCut,
  onMotion,
  touch,
}: {
  doc: EditDoc;
  parts: Placed[];
  time: number;
  selected: string[];
  onSelect: (ids: string[]) => void;
  onSeek: (t: number) => void;
  /** A word's right spelling. */
  onFix: (id: string, text: string) => void;
  onHide: (ids: string[], hidden: boolean) => void;
  /** Highlights words in the captions, or stops doing that. */
  onHighlight: (ids: string[], on: boolean) => void;
  onCut: (ids: string[]) => void;
  /** Puts a motion graphic over these words, and says why not if it cannot. Left out where the server has no motion graphics. */
  onMotion?: (ids: string[]) => string | null;
  /** Used with a finger: there is no double-click. */
  touch?: boolean;
}) {
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [several, setSeveral] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const after = useRef<HTMLSpanElement>(null);
  /** Where a run of chosen words was started, and whether the pointer is being dragged from there. */
  const anchor = useRef<string | null>(null);
  const dragging = useRef(false);

  // The player moves many times a second and a long clip has thousands of words: the words are sorted once for a version, and drawn again only when the
  // one being said, or what is chosen, changes.
  const sections = useMemo(() => sectionsOf(doc, parts), [doc, parts]);
  const all = useMemo(() => sections.flatMap(({ words }) => words.map(([id]) => id)), [sections]);
  // Whether cutting what is chosen leaves a video.
  const canCut = useMemo(() => selected.length > 0 && !!cutWords(doc, selected), [doc, selected]);
  const run = (from: string, to: string) => {
    const [a, b] = [all.indexOf(from), all.indexOf(to)];
    return a < 0 || b < 0 ? [to] : all.slice(Math.min(a, b), Math.max(a, b) + 1);
  };
  const clear = () => onSelect([]);
  /** Why no graphic could be added over the chosen words. */
  const [noMotion, setNoMotion] = useState("");
  useEffect(() => setNoMotion(""), [selected]);
  // With nothing chosen there is no run to add to.
  useEffect(() => {
    if (!selected.length) setSeveral(false);
  }, [selected.length]);

  useEffect(() => {
    const up = () => (dragging.current = false);
    window.addEventListener("pointerup", up);
    return () => window.removeEventListener("pointerup", up);
  }, []);

  // While it plays, the word being said is kept in sight, by scrolling the words' own box and not the page.
  const playing = sections.flatMap(({ part, words }) => words.filter(([, word]) => isNow(part, word, time)).map(([id]) => id))[0];
  useEffect(() => {
    const holder = box.current;
    const word = holder?.querySelector<HTMLElement>("[data-now]");
    if (!holder || !word) return;
    const top = word.offsetTop;
    if (top < holder.scrollTop || top + word.offsetHeight > holder.scrollTop + holder.clientHeight) holder.scrollTop = top - holder.clientHeight / 3;
  }, [playing]);

  function save(event: FormEvent) {
    event.preventDefault();
    if (editing) onFix(editing.id, editing.text);
    setEditing(null);
  }
  const fix = (id: string) => {
    const word = doc.captions.words[id];
    if (word) setEditing({ id, text: word.show ?? word.text });
  };
  const one = selected.length === 1 ? selected[0]! : null;
  const allHidden = selected.length > 0 && selected.every((id) => doc.captions.words[id]?.hidden);

  // The words' own handlers find what the screen has now, so that the list need not be made again for them.
  const latest = useRef({ selected, several, one, run, onSelect, onSeek, save, fix });
  latest.current = { selected, several, one, run, onSelect, onSeek, save, fix };

  const list = useMemo(() => {
    const chosen = new Set(selected);
    return sections.map(({ part, words }, index) => (
      <section key={part.id} className="words-part" aria-label={`Words of part ${index + 1}`}>
        <h3 className="muted small">Part {index + 1}</h3>
        <div className="words">
          {words.map(([id, word]) => {
            if (editing?.id === id) {
              return (
                <form key={id} className="word-form" onSubmit={(event) => latest.current.save(event)}>
                  <input
                    className="field"
                    aria-label={`Caption for "${word.text}"`}
                    autoFocus
                    value={editing.text}
                    maxLength={100}
                    onChange={(event) => setEditing({ id, text: event.target.value })}
                    onKeyDown={(event) => event.key === "Escape" && setEditing(null)}
                  />
                  <Button type="submit" variant="primary">
                    Save
                  </Button>
                  <Button type="button" variant="plain" onClick={() => setEditing(null)}>
                    Cancel
                  </Button>
                </form>
              );
            }
            return (
              <button
                key={id}
                type="button"
                className="word"
                aria-pressed={chosen.has(id)}
                data-hidden={word.hidden || undefined}
                data-changed={word.show !== undefined || undefined}
                data-now={id === playing || undefined}
                title={word.hidden ? "Not in the captions" : word.show !== undefined ? `Heard as "${word.text}"` : undefined}
                onPointerDown={(event) => {
                  if (event.button !== 0 || event.shiftKey || latest.current.several || event.pointerType === "touch") return;
                  anchor.current = id;
                  dragging.current = true;
                }}
                onPointerEnter={() => {
                  if (dragging.current && anchor.current) latest.current.onSelect(latest.current.run(anchor.current, id));
                }}
                onClick={(event) => {
                  const now = latest.current;
                  if ((event.shiftKey || now.several) && now.selected.length && anchor.current) return now.onSelect(now.run(anchor.current, id));
                  anchor.current = id;
                  // A second click on the chosen word lets go of it.
                  now.onSelect(now.one === id && event.detail < 2 ? [] : [id]);
                  now.onSeek(part.start + Math.max(0, word.s - part.in) + 0.01);
                }}
                onDoubleClick={() => latest.current.fix(id)}
              >
                {word.show ?? word.text}
              </button>
            );
          })}
        </div>
      </section>
    ));
  }, [sections, selected, editing, playing]);

  return (
    <div className="stack">
      {/* (Seen only with the keyboard on it: every word is a stop of the Tab key, and what comes after is hundreds of them away.) */}
      {touch ? null : (
        <button type="button" className="btn plain skip-words" onClick={() => after.current?.focus()}>
          Skip the words
        </button>
      )}
      <div className="transcript" ref={box} onKeyDown={(event) => event.key === "Escape" && !editing && clear()}>
        {list}
      </div>
      {/* Below the words: a bar that grows when a word is chosen must not move the word from under the second click. */}
      <div className="row transcript-tools" role="toolbar" aria-label="Chosen words">
        {selected.length ? (
          <>
            <span className="muted small">{selected.length === 1 ? "1 word" : `${selected.length} words`}</span>
            <Button variant="danger" onClick={() => onCut(selected)} disabled={!canCut} title="Delete">
              Cut from video
            </Button>
            {onMotion ? <Button onClick={() => setNoMotion(onMotion(selected) ?? "")}>Add motion</Button> : null}
            {one ? <Button onClick={() => fix(one)}>Fix word</Button> : null}
            <Button aria-pressed={highlighted(doc, selected)} onClick={() => onHighlight(selected, !highlighted(doc, selected))}>
              Highlight
            </Button>
            <Button onClick={() => onHide(selected, !allHidden)}>{allHidden ? "Show in captions" : "Hide from captions"}</Button>
            <Button aria-pressed={several} onClick={() => setSeveral(!several)}>
              Select several
            </Button>
            <Button variant="plain" onClick={clear}>
              Clear
            </Button>
          </>
        ) : (
          <span className="muted small">{touch ? "Tap a word to cut it or fix it." : "Choose words to cut them or fix them. Double-click a word to correct it."}</span>
        )}
      </div>
      {noMotion ? (
        <p className="notice small" role="alert">
          {noMotion}
        </p>
      ) : null}
      <span className="skip-end" ref={after} tabIndex={-1} />
    </div>
  );
}

/** Whether the player, at `time` of the clip, is saying this word of this part. */
function isNow(part: Placed, word: Word, time: number): boolean {
  return time >= part.start + Math.max(0, word.s - part.in) && time < part.start + (word.e - part.in);
}
