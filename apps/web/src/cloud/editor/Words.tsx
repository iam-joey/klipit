// What is said, part by part. A word is clicked to go to it and to change what the caption says for it.

import type { EditDoc, Placed } from "@editdoc/index.ts";
import { useState, type FormEvent } from "react";
import { Button } from "../../ui";
import { wordsOf } from "./model";

export function Words({ doc, parts, time, onSeek, onChange }: { doc: EditDoc; parts: Placed[]; time: number; onSeek: (t: number) => void; onChange: (id: string, text: string) => void }) {
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null);

  function save(event?: FormEvent) {
    event?.preventDefault();
    if (editing) onChange(editing.id, editing.text);
    setEditing(null);
  }

  return (
    <div className="stack">
      {parts.map((part, index) => (
        <section key={part.id} className="words-part" aria-label={`Words of part ${index + 1}`}>
          <h3 className="muted small">Part {index + 1}</h3>
          <div className="words">
            {wordsOf(doc, part).map(([id, word]) => {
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
                    <Button
                      type="button"
                      onClick={() => {
                        onChange(id, "");
                        setEditing(null);
                      }}
                    >
                      Remove from captions
                    </Button>
                    <Button type="button" variant="plain" onClick={() => setEditing(null)}>
                      Cancel
                    </Button>
                  </form>
                );
              }
              const at = part.start + Math.max(0, word.s - part.in);
              const now = time >= at && time < part.start + (word.e - part.in);
              return (
                <button
                  key={id}
                  type="button"
                  className="word"
                  data-hidden={word.hidden || undefined}
                  data-changed={word.show !== undefined || undefined}
                  data-now={now || undefined}
                  title={word.hidden ? "Not in the captions. Click to put it back." : word.show !== undefined ? `Heard as "${word.text}"` : undefined}
                  onClick={() => {
                    onSeek(at + 0.01);
                    setEditing({ id, text: word.show ?? word.text });
                  }}
                >
                  {word.show ?? word.text}
                </button>
              );
            })}
          </div>
        </section>
      ))}
    </div>
  );
}
