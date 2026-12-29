import { useEffect, useId, useRef, useState } from "react";
import type { Card } from "../../bridge/types";
import { SCORE_LABELS, scoreText } from "../../lib/results";
import { ProgressBar } from "../../ui";

/** A signed amount of points as a person reads it: "+0.4", "−0.3" (a real minus sign, which reads clearly beside a plus). */
export const signed = (points: number) => `${points > 0 ? "+" : "−"}${Math.abs(points).toFixed(1)}`;

/** The score chip of a clip card. Pressing it (or pointing at it) opens how the score came about: the five ratings, what the study of hit reels moved, and what the score means. */
export function ScoreDetails({ card }: { card: Card }) {
  const id = useId();
  const [pinned, setPinned] = useState(false);
  const [hover, setHover] = useState(false);
  const holder = useRef<HTMLSpanElement>(null);
  const open = pinned || hover;
  // Escape, or a press anywhere else, puts it away.
  useEffect(() => {
    if (!pinned) return;
    const away = (event: Event) => {
      if (event instanceof KeyboardEvent ? event.key === "Escape" : !holder.current?.contains(event.target as Node)) {
        setPinned(false);
        setHover(false);
      }
    };
    document.addEventListener("keydown", away);
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("keydown", away);
      document.removeEventListener("pointerdown", away);
    };
  }, [pinned]);
  return (
    <span className="score-holder" ref={holder} onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
      <button type="button" className="score" aria-expanded={open} aria-controls={id} aria-label={`Score ${scoreText(card.shown)} out of 10, ${card.label}. How it was worked out`} onClick={() => setPinned(!pinned)}>
        {scoreText(card.shown)}
        <small> / 10</small>
        <small className="score-label"> · {card.label}</small>
      </button>
      {open ? (
        <div id={id} className="score-pop" role="group" aria-label={`How the score of ${card.title} was worked out`}>
          {card.scores ? (
            <>
              <strong className="small">Claude rated it, out of 10</strong>
              <div className="score-bars" aria-label="The five scores">
                {SCORE_LABELS.map(([key, label]) => (
                  <span key={key} style={{ display: "contents" }}>
                    <span>{label}</span>
                    <ProgressBar value={card.scores![key] * 10} label={label} />
                    <span>{card.scores![key]}</span>
                  </span>
                ))}
              </div>
            </>
          ) : null}
          {card.adjustments && card.adjustments.length > 0 ? (
            <>
              <strong className="small">Moved by what worked in hit reels</strong>
              <ul className="score-moves" aria-label="What moved the score">
                {card.adjustments.map((move) => (
                  <li key={move.reason}>
                    <span className={move.points > 0 ? "up" : "down"}>{signed(move.points)}</span>
                    <span>{move.reason}</span>
                  </li>
                ))}
              </ul>
            </>
          ) : null}
          <p className="muted small">Claude's judgment of the clip's hook, whether it stands alone, the moment, how shareable it is and its energy. It is not real views, which depend a lot on your page and audience.</p>
          <p className="muted small">Weak under 5 · Good 5–6.9 · Strong 7–7.9 · Banger 8 and up. The ratings are averaged, then stretched so a really good clip reads 8 or more.</p>
        </div>
      ) : null}
    </span>
  );
}
