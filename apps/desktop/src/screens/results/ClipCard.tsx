import { useState } from "react";
import type { Card, QuickLook } from "../../bridge/types";
import { lookSource } from "../../lib/look";
import { useBridge } from "../../context";
import { SCORE_LABELS, formatClock, plural, recipeLabel, scoreText } from "../../lib/results";
import { Badge, Button, ProgressBar } from "../../ui";

/** One clip: a preview to play, its hook title, score, kind and the reason it was picked. */
export function ClipCard({ card, ticked, onTick, onChat, chatting, edited, look }: { card: Card; ticked: boolean; onTick: (on: boolean) => void; onChat?: () => void; chatting?: boolean; edited?: boolean; look?: QuickLook }) {
  const bridge = useBridge();
  const [open, setOpen] = useState(false);
  const poster = card.poster ? bridge.assetUrl(card.poster) : undefined;
  return (
    <article className={`clip ${ticked ? "" : "unticked"}`} aria-label={card.title}>
      <div className="clip-media">
        {look ? <video controls preload="metadata" src={lookSource(bridge, look)} aria-label={`Quick look at ${card.title} with your changes`} /> : card.preview ? <video controls preload="none" poster={poster} src={`${bridge.assetUrl(card.preview)}?v=${card.preview_version}`} aria-label={`Preview of ${card.title}`} /> : poster ? <img src={poster} alt="" /> : <span>Making the preview…</span>}
      </div>
      <div className="clip-body">
        <div className="clip-title">
          <input type="checkbox" checked={ticked} onChange={(e) => onTick(e.target.checked)} aria-label={`Export ${card.title}`} />
          <h3>{card.title}</h3>
        </div>
        <div className="wrap">
          <button type="button" className="score" aria-expanded={open} aria-label={`Score ${scoreText(card.total)} out of 10. Show the five scores`} onClick={() => setOpen(!open)}>
            {scoreText(card.total)}
            <small> / 10</small>
          </button>
          <Badge>{card.category_label}</Badge>
          {card.length_kind ? <Badge title={card.recipe ? `Picked as a ${card.length_kind} clip, edited as ${recipeLabel(card.recipe)}` : `Picked as a ${card.length_kind} clip`}>{card.length_kind === "short" ? "Short" : "Long"}{card.recipe ? ` · ${recipeLabel(card.recipe)}` : ""}</Badge> : null}
          {card.doubtful_words > 0 ? <Badge tone="warn" title={`${plural(card.doubtful_words, "word")} the speech model was not sure of`}>Check captions</Badge> : null}
          {card.risky ? <Badge tone="warn" title="Something here a platform could take down">Check before posting</Badge> : null}
          {edited ? <Badge tone="good" title={look ? "You changed this clip in the chat. This is a quick, smaller look at it as it is now; an export is at full quality and uses your changes." : "You changed this clip in the chat. The preview here is from before; the chat shows the new one, and an export uses your changes."}>Edited in chat</Badge> : null}
          {card.exported.map((file) => (
            <Badge key={file.size} tone="good" title={file.path}>
              Exported ({file.size})
            </Badge>
          ))}
        </div>
        <p className="muted small">{card.reason}</p>
        {card.length_note ? <p className="small" style={{ color: "var(--warn)" }}>{card.length_note}</p> : null}
        {open && card.scores ? (
          <div className="score-bars" aria-label="The five scores">
            {SCORE_LABELS.map(([id, label]) => (
              <span key={id} style={{ display: "contents" }}>
                <span>{label}</span>
                <ProgressBar value={card.scores![id] * 10} label={label} />
                <span>{card.scores![id]}</span>
              </span>
            ))}
          </div>
        ) : null}
        <div className="row spread" style={{ marginTop: "auto" }}>
          <span className="muted small">{formatClock(card.seconds)}</span>
          {onChat ? (
            <Button variant="plain" aria-pressed={chatting} aria-label={`Edit ${card.title} with chat`} onClick={onChat}>
              Edit with chat
            </Button>
          ) : null}
        </div>
      </div>
    </article>
  );
}
