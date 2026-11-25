import { useEffect, useRef, useState } from "react";
import type { Card, QuickLook, SongCard } from "../../bridge/types";
import { lookSource } from "../../lib/look";
import { toProblem } from "../../lib/problem";
import { useBridge } from "../../context";
import { SCORE_LABELS, formatClock, plural, recipeLabel, scoreText } from "../../lib/results";
import { Badge, Button, ProgressBar } from "../../ui";

/** The song to add in Instagram, where to start it and how loud; the exported video is the voice alone, and the preview plays the song. */
function Song({ song, title }: { song: SongCard; title: string }) {
  const bridge = useBridge();
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <div className="song" role="group" aria-label={`Song to add in Instagram for ${title}`}>
      <div className="row spread">
        <strong className="small">Add in Instagram</strong>
        <Button
          variant="plain"
          aria-label={`Copy the song for ${title}`}
          onClick={() =>
            bridge.copyText(song.text).then(() => {
              setCopied(true);
              clearTimeout(timer.current);
              timer.current = setTimeout(() => setCopied(false), 2000);
            }, () => {})
          }
        >
          {copied ? "Copied" : "Copy"}
        </Button>
      </div>
      <p className="small">
        <strong>{song.song.title}</strong> · {song.song.artist}
      </p>
      {song.backup ? <p className="muted small">Backup: {song.backup.title} · {song.backup.artist} (start at {song.backup.start})</p> : null}
      <p className="muted small">{song.start_line}</p>
      <p className="muted small">Music volume about {song.volume}%; keep the original audio at 100%.</p>
    </div>
  );
}

/** A name for a file from a title: no slashes or other characters a Mac file name cannot have. */
const fileName = (title: string) => title.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 90) || "clip";

/** The Instagram post of a clip: its cover (made when the card is first shown, or after the hook title changed) with Save, and the caption with Copy. */
function Post({ videoKey, card }: { videoKey: string; card: Card }) {
  const bridge = useBridge();
  const [made, setMade] = useState<{ title: string; file: string } | null>(null);
  const [copied, setCopied] = useState(false);
  const [saved, setSaved] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  // The cover is made from the hook title, so a card with none (not made yet, or the title was changed) asks for it.
  useEffect(() => {
    if (card.cover) return;
    let current = true;
    setFailed(null);
    bridge.makeCover(videoKey, card.id).then((file) => current && setMade({ title: card.title, file }), (thrown) => current && setFailed(toProblem(thrown).message));
    return () => {
      current = false;
    };
  }, [bridge, videoKey, card.id, card.title, card.cover]);
  const file = card.cover ?? (made?.title === card.title ? made.file : null);
  const flash = (set: (on: boolean) => void) => {
    set(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => set(false), 2000);
  };
  return (
    <div className="post" role="group" aria-label={`Instagram post for ${card.title}`}>
      <div className="row spread">
        <strong className="small">Instagram post</strong>
        <div className="row">
          <Button
            variant="plain"
            disabled={!file}
            aria-label={`Save the cover for ${card.title}`}
            onClick={() =>
              bridge.saveCover(videoKey, card.id, `${fileName(card.title)} - cover.jpg`).then((did) => did && flash(setSaved), (thrown) => setFailed(toProblem(thrown).message))
            }
          >
            {saved ? "Saved" : "Save cover"}
          </Button>
          {card.post ? (
            <Button variant="plain" aria-label={`Copy the caption for ${card.title}`} onClick={() => bridge.copyText(card.post!).then(() => flash(setCopied), () => {})}>
              {copied ? "Copied" : "Copy caption"}
            </Button>
          ) : null}
        </div>
      </div>
      <div className="post-body">
        <div className="cover">{file ? <img src={`${bridge.assetUrl(file)}?v=${card.cover_version ?? made?.file ?? 0}`} alt={`Cover for ${card.title}`} /> : <span>{failed ? "No cover" : "Making the cover…"}</span>}</div>
        {card.post ? (
          <div className="stack" style={{ gap: 2 }}>
            <p className={`small post-text ${all ? "" : "clamped"}`}>{card.post}</p>
            <Button variant="plain" aria-expanded={all} onClick={() => setAll(!all)}>
              {all ? "Show less" : "Show all"}
            </Button>
          </div>
        ) : (
          <p className="muted small">No caption yet. Export writes one when the model is asked.</p>
        )}
      </div>
      {failed ? <p className="small" style={{ color: "var(--warn)" }}>{failed}</p> : null}
    </div>
  );
}

/** One clip: a preview to play, its hook title, score, kind and the reason it was picked. */
export function ClipCard({ card, videoKey, ticked, onTick, onChat, chatting, edited, look }: { card: Card; videoKey?: string; ticked: boolean; onTick: (on: boolean) => void; onChat?: () => void; chatting?: boolean; edited?: boolean; look?: QuickLook }) {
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
        {videoKey ? <Post videoKey={videoKey} card={card} /> : null}
        {card.song ? <Song song={card.song} title={card.title} /> : null}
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
