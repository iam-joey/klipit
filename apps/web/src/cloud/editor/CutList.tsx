// What was cut out of the talk and why: the total in one line, how hard to cut, and each cut by its kind, to be heard with and without, and brought back.

import type { CutStrength, EditDoc } from "@editdoc/index.ts";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "../../ui";
import { CUT_KINDS, cutsTold, cutSummary, heardAround, strengthOf, type Told } from "./cuts";
import type { EditMedia } from "./edits";
import { clock } from "./model";
import { useStretchPlayer } from "./useStretchPlayer";

const ONE = { filler: "Filler word", pause: "Pause", false_start: "False start", retake: "Repeated take", hand: "Cut by you" } as const;
const STRENGTHS: [CutStrength, string][] = [
  ["light", "Cut less"],
  ["normal", "Normal"],
  ["strong", "Cut more"],
];
/** With no more cuts than this, every kind is open from the start. */
const ALL_OPEN = 12;

export function CutList({ doc, media, busy, onSeek, onListen, onStrength, onBack, onBackAll, onAgain }: { doc: EditDoc; media: EditMedia; /** A change is on its way to the server. */ busy: boolean; /** Shows a moment of the video. */ onSeek: (t: number) => void; /** A cut is about to be played at this moment of the video: the picture stops there. */ onListen: (t: number) => void; onStrength: (strength: CutStrength) => void; onBack: (id: string) => void; onBackAll: (ids: string[]) => void; onAgain: (id: string) => void }) {
  // The switch shows what was asked for at once, not only when the server has answered.
  const [asked, setAsked] = useState<CutStrength | null>(null);
  useEffect(() => {
    if (!busy) setAsked(null);
  }, [busy, asked]);
  // Not again for every frame of the player.
  const told = useMemo(() => cutsTold(doc), [doc]);
  const summary = useMemo(() => cutSummary(doc), [doc]);
  const { playing, failed, play, stop } = useStretchPlayer(media.videoUrl, media.start);
  // What is playing was of the video as it was.
  useEffect(() => stop(), [doc, stop]);
  /** The kinds the person opened or closed. */
  const [opened, setOpened] = useState<Record<string, boolean>>({});

  const latest = useRef({ doc, onSeek, onListen, onBack, onBackAll, onAgain });
  latest.current = { doc, onSeek, onListen, onBack, onBackAll, onAgain };
  const groups = useMemo(() => {
    const hear = (id: string, at: number, which: "cut" | "original") => {
      const name = `${which}:${id}`;
      if (playing === name) return stop();
      const heard = heardAround(latest.current.doc, id);
      if (!media.videoUrl || !heard) return latest.current.onSeek(at);
      latest.current.onListen(at);
      play(name, heard[which]);
    };
    const row = ({ id, cut, out, words, at }: Told) => {
      const what = words ? (words.length > 60 ? `${words.slice(0, 60)}…` : words) : `${(cut.out - cut.in).toFixed(1)} s of silence`;
      const name = `${what} at ${clock(at)}`;
      return (
        <li key={id} className="row" data-kept={!out || undefined}>
          <button type="button" className="cut-what" aria-label={`${playing === `cut:${id}` ? "Stop" : out ? "Hear it with the cut" : "Hear it"}: ${name}`} onClick={() => hear(id, at, "cut")}>
            <span className="muted small">
              {ONE[cut.reason]} at {clock(at)}
              {playing === `cut:${id}` ? " · playing" : ""}
            </span>
            <span>{words ? (out ? <s>{words}</s> : words) : what}</span>
          </button>
          {media.videoUrl ? (
            <Button variant="plain" aria-label={`${playing === `original:${id}` ? "Stop" : "Hear the original"}: ${name}`} onClick={() => hear(id, at, "original")}>
              {playing === `original:${id}` ? "Stop" : "Original"}
            </Button>
          ) : null}
          {out ? (
            <Button onClick={() => latest.current.onBack(id)}>Bring back</Button>
          ) : (
            <Button variant="plain" onClick={() => latest.current.onAgain(id)}>
              Cut again
            </Button>
          )}
        </li>
      );
    };
    return CUT_KINDS.flatMap(({ reason, heading }) => {
      const of = told.filter((one) => one.cut.reason === reason);
      if (!of.length) return [];
      const open = opened[reason] ?? told.length <= ALL_OPEN;
      const out = of.filter((one) => one.out).map((one) => one.id);
      return [
        <section key={reason}>
          <div className="row spread">
            <h3>
              <button type="button" className="cut-kind" aria-expanded={open} onClick={() => setOpened((was) => ({ ...was, [reason]: !open }))}>
                {heading} <span className="muted">{of.length}</span>
              </button>
            </h3>
            {out.length ? (
              <Button variant="plain" aria-label={`Bring back all: ${heading}`} onClick={() => latest.current.onBackAll(out)}>
                Bring back all
              </Button>
            ) : null}
          </div>
          {open ? (
            <ul className="cut-list" aria-label={heading}>
              {of.map(row)}
            </ul>
          ) : null}
        </section>,
      ];
    });
  }, [told, opened, playing, media.videoUrl, play, stop]);

  // Where no record says at which strength it is taken, the switch would change nothing.
  const graded = Object.values(doc.cuts ?? {}).some((cut) => cut.level !== undefined);
  return (
    <div className="stack">
      <p className="cut-summary" aria-live="polite">
        {summary}
      </p>
      {graded ? (
        <>
          <fieldset className="row strength">
            <legend className="muted small">How much to cut</legend>
            {STRENGTHS.map(([value, label]) => (
              <label key={value} className="strength-one">
                <input type="radio" name="strength" value={value} checked={(asked ?? strengthOf(doc)) === value} onChange={() => (setAsked(value), onStrength(value))} />
                {label}
              </label>
            ))}
          </fieldset>
          <p className="muted small">Changing this costs nothing. Export makes the new video.</p>
        </>
      ) : null}
      {told.length ? (
        <>
          <p className="muted small">{media.videoUrl ? "Tap a cut to hear that place without it. “Original” plays it as it was said." : "This video has no sound to play here. Tap a cut to see where it is."}</p>
          {failed ? (
            <p className="notice small" role="alert">
              That could not be played. Try again.
            </p>
          ) : null}
          <div className="stack cut-groups" role="group" aria-label="Cuts">
            {groups}
          </div>
        </>
      ) : (
        <p className="muted small">Nothing is cut out at this strength.</p>
      )}
    </div>
  );
}
