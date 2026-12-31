// What is said, part by part, and the way to cut by it. A click on a word goes to it and chooses it; Shift-click (or dragging, or "Select several")
// chooses a run of words. What is chosen can be cut out of the video or hidden from the captions, and one word can be given its right spelling in place.

import type { EditDoc, Placed, Word } from "@editdoc/index.ts";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Button } from "../../ui";
import { wordsOf } from "./model";

export function Transcript({
  doc,
  parts,
  time,
  selected,
  onSelect,
  onSeek,
  onFix,
  onHide,
  onCut,
  canCut,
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
  onCut: (ids: string[]) => void;
  /** Whether cutting what is chosen leaves a video. */
  canCut: boolean;
}) {
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);
  const [several, setSeveral] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  /** Where a run of chosen words was started, and whether the pointer is being dragged from there. */
  const anchor = useRef<string | null>(null);
  const dragging = useRef(false);

  const sections = parts.map((part) => ({ part, words: wordsOf(doc, part) }));
  const all = sections.flatMap(({ words }) => words.map(([id]) => id));
  const chosen = new Set(selected);
  const run = (from: string, to: string) => {
    const [a, b] = [all.indexOf(from), all.indexOf(to)];
    return a < 0 || b < 0 ? [to] : all.slice(Math.min(a, b), Math.max(a, b) + 1);
  };
  const clear = () => onSelect([]);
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

  return (
    <div className="stack">
      <div className="transcript" ref={box} onKeyDown={(event) => event.key === "Escape" && !editing && clear()}>
        {sections.map(({ part, words }, index) => (
          <section key={part.id} className="words-part" aria-label={`Words of part ${index + 1}`}>
            <h3 className="muted small">Part {index + 1}</h3>
            <div className="words">
              {words.map(([id, word]) => {
                if (editing?.id === id) {
                  return (
                    <form key={id} className="word-form" onSubmit={save}>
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
                    data-now={isNow(part, word, time) || undefined}
                    title={word.hidden ? "Not in the captions" : word.show !== undefined ? `Heard as "${word.text}"` : undefined}
                    onPointerDown={(event) => {
                      if (event.button !== 0 || event.shiftKey || several || event.pointerType === "touch") return;
                      anchor.current = id;
                      dragging.current = true;
                    }}
                    onPointerEnter={() => {
                      if (dragging.current && anchor.current) onSelect(run(anchor.current, id));
                    }}
                    onClick={(event) => {
                      if ((event.shiftKey || several) && selected.length && anchor.current) return onSelect(run(anchor.current, id));
                      anchor.current = id;
                      // A second click on the chosen word lets go of it.
                      onSelect(one === id && event.detail < 2 ? [] : [id]);
                      onSeek(part.start + Math.max(0, word.s - part.in) + 0.01);
                    }}
                    onDoubleClick={() => fix(id)}
                  >
                    {word.show ?? word.text}
                  </button>
                );
              })}
            </div>
          </section>
        ))}
      </div>
      {/* Below the words: a bar that grows when a word is chosen must not move the word from under the second click. */}
      <div className="row transcript-tools" role="toolbar" aria-label="Chosen words">
        {selected.length ? (
          <>
            <span className="muted small">{selected.length === 1 ? "1 word" : `${selected.length} words`}</span>
            <Button variant="danger" onClick={() => onCut(selected)} disabled={!canCut} title="Delete">
              Cut from video
            </Button>
            {one ? <Button onClick={() => fix(one)}>Fix word</Button> : null}
            <Button onClick={() => onHide(selected, !allHidden)}>{allHidden ? "Show in captions" : "Hide from captions"}</Button>
            <Button aria-pressed={several} onClick={() => setSeveral(!several)}>
              Select several
            </Button>
            <Button variant="plain" onClick={clear}>
              Clear
            </Button>
          </>
        ) : (
          <span className="muted small">Choose words to cut them or fix them. Double-click a word to correct it.</span>
        )}
      </div>
    </div>
  );
}

/** Whether the player, at `time` of the clip, is saying this word of this part. */
function isNow(part: Placed, word: Word, time: number): boolean {
  return time >= part.start + Math.max(0, word.s - part.in) && time < part.start + (word.e - part.in);
}
