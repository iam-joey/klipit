import { useEffect, useId, useRef, useState } from "react";
import type { Card, InstagramPost, QuickLook, SongCard } from "../../bridge/types";
import { latestPerAccount } from "../../lib/instagram";
import { lookSource } from "../../lib/look";
import { versioned } from "../../lib/platform";
import { toProblem } from "../../lib/problem";
import { useBridge } from "../../context";
import { formatClock, hasMature, plural, recipeLabel } from "../../lib/results";
import { Badge, Button } from "../../ui";
import { PostLine } from "./InstagramStatus";
import { ScoreDetails } from "./ScoreDetails";
import { musicEnabled } from "../../lib/flags";

/** A name for a file from a title: no slashes or other characters a Mac file name cannot have. */
const fileName = (title: string) => title.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 90) || "clip";

/** A button that says "Copied" for a moment after it has copied. */
function useFlash() {
  const [on, setOn] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  return [
    on,
    () => {
      setOn(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setOn(false), 2000);
    },
  ] as const;
}

/** The song to add in Instagram on one line, with where to start it and how loud; the backup and the sentences are one press away. A clean export is the voice alone, and the preview plays the song. */
function Song({ song, title }: { song: SongCard; title: string }) {
  const bridge = useBridge();
  const [copied, flash] = useFlash();
  const [more, setMore] = useState(false);
  const detailsId = useId();
  const by = song.song.artist ? ` — ${song.song.artist}` : "";
  return (
    <div className="song" role="group" aria-label={`Song to add in Instagram for ${title}`}>
      <div className="panel-row">
        <p className="song-line" title={`${song.song.title}${by}`}>
          <span aria-hidden>♪ </span>
          <strong>{song.song.title}</strong>
          {by} <span className="muted">· start {song.song.start} · {song.volume}%</span>
        </p>
        <Button aria-label={`Copy the song for ${title}`} onClick={() => bridge.copyText(song.text).then(flash, () => {})}>
          {copied ? "Copied" : "Copy"}
        </Button>
      </div>
      <Button variant="plain" className="more" aria-expanded={more} aria-controls={detailsId} onClick={() => setMore(!more)}>
        {more ? "Hide details" : "Details"}
      </Button>
      {more ? (
        <div id={detailsId} className="song-details">
          {song.backup ? <p className="muted small">Backup: {song.backup.title} · {song.backup.artist} (start at {song.backup.start})</p> : null}
          <p className="muted small">{song.start_line}</p>
          <p className="muted small">Music volume about {song.volume}%; keep the original audio at 100%.</p>
        </div>
      ) : null}
    </div>
  );
}

/** The cover of a clip, made when the card is first shown or after the hook title changed. A card whose cover is made already does not ask. */
function useCover(videoKey: string | undefined, card: Card) {
  const bridge = useBridge();
  const [made, setMade] = useState<{ title: string; file: string } | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    if (card.cover || !videoKey) return;
    let current = true;
    setFailed(null);
    bridge.makeCover(videoKey, card.id).then((file) => current && setMade({ title: card.title, file }), (thrown) => current && setFailed(toProblem(thrown).message));
    return () => {
      current = false;
    };
  }, [bridge, videoKey, card.id, card.title, card.cover]);
  return { file: card.cover ?? (made?.title === card.title ? made.file : null), made, failed, setFailed };
}

/** The Instagram caption of a clip, with Copy. */
function Caption({ card }: { card: Card }) {
  const bridge = useBridge();
  const [copied, flash] = useFlash();
  const [all, setAll] = useState(false);
  if (!card.post) return <p className="muted small">No caption yet. Export writes one when the model is asked.</p>;
  return (
    <div className="panel-row top">
      <div className="stack grow" style={{ gap: 2 }}>
        <p className={`small post-text ${all ? "" : "clamped"}`}>{card.post}</p>
        <Button variant="plain" className="more" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? "Show less" : "Show all"}
        </Button>
      </div>
      <Button aria-label={`Copy the caption for ${card.title}`} onClick={() => bridge.copyText(card.post!).then(flash, () => {})}>
        {copied ? "Copied" : "Copy caption"}
      </Button>
    </div>
  );
}

/** The cover picture of a clip, with Save. */
function Cover({ videoKey, card, cover }: { videoKey?: string; card: Card; cover: ReturnType<typeof useCover> }) {
  const bridge = useBridge();
  const [saved, flash] = useFlash();
  const { file, made, failed, setFailed } = cover;
  return (
    <div className="panel-row top">
      <div className="cover">{file ? <img src={versioned(bridge.assetUrl(file), card.cover_version ?? made?.file ?? 0)} alt={`Cover for ${card.title}`} /> : <span>{failed ? "No cover" : "Making the cover…"}</span>}</div>
      <div className="stack grow" style={{ gap: 6 }}>
        <p className="muted small">The picture to use as the cover of the Reel.</p>
        {failed ? <p className="small" style={{ color: "var(--warn)" }}>{failed}</p> : null}
      </div>
      <Button
        disabled={!file || !videoKey}
        aria-label={`Save the cover for ${card.title}`}
        onClick={() => videoKey && bridge.saveCover(videoKey, card.id, `${fileName(card.title)} - cover.jpg`).then((did) => did && flash(), (thrown) => setFailed(toProblem(thrown).message))}
      >
        {saved ? "Saved" : "Save cover"}
      </Button>
    </div>
  );
}

type Tab = "caption" | "cover" | "song";
const TAB_LABELS: Record<Tab, string> = { caption: "Caption", cover: "Cover", song: "Song" };

/** One clip: a preview to play, its hook title, the score and what it is, and one of its Instagram caption, cover and song at a time. */
export function ClipCard({ card, videoKey, ticked, onTick, onOpen, onChat, onStyle, chatting, edited, look, instagram, onPost, current, onCurrent }: { card: Card; videoKey?: string; /** Whether the clip is ticked for export, with the box to tick it; the clip's own page has neither. */ ticked?: boolean; onTick?: (on: boolean) => void; /** Opens the clip's own page. */ onOpen?: () => void; onChat?: () => void; onStyle?: () => void; chatting?: boolean; edited?: boolean; look?: QuickLook; /** Where each post of this clip to Instagram stands (the card shows a line for each). */ instagram?: { posts: InstagramPost[]; onChanged: (post: InstagramPost) => void; onGone: (id: string) => void }; /** "Post to Instagram" was pressed. */ onPost?: () => void; /** The keyboard shortcuts act on this clip. */ current?: boolean; /** Played, clicked or focused: the keyboard goes to this clip. */ onCurrent?: () => void }) {
  const bridge = useBridge();
  const base = useId();
  const poster = card.poster ? bridge.assetUrl(card.poster) : undefined;
  const cover = useCover(videoKey, card);
  const posts = instagram ? latestPerAccount(instagram.posts, card.id) : [];
  const tabs: Tab[] = [...(videoKey ? (["caption", "cover"] as const) : []), ...(card.song && musicEnabled() ? (["song"] as const) : [])];
  const [chosen, setChosen] = useState<Tab | null>(null);
  const tab = chosen && tabs.includes(chosen) ? chosen : (tabs[0] ?? null);
  const check = card.doubtful_words > 0 ? `${plural(card.doubtful_words, "word")} the speech model was not sure of. Play the clip and check its captions${onChat ? "; Edit with chat can fix the wording" : ""}.` : "";
  const move = (from: Tab, by: number) => {
    const next = tabs[(tabs.indexOf(from) + by + tabs.length) % tabs.length];
    setChosen(next);
    document.getElementById(`${base}-tab-${next}`)?.focus();
  };
  return (
    <article className={`clip ${ticked === false ? "unticked" : ""} ${current ? "current" : ""}`} aria-label={card.title} data-clip-id={card.id} onPointerDown={onCurrent} onFocus={onCurrent}>
      <div className="clip-media">
        {look ? <video controls preload="metadata" onPlay={onCurrent} src={lookSource(bridge, look)} aria-label={`Quick look at ${card.title} with your changes`} /> : card.preview ? <video controls preload="none" onPlay={onCurrent} poster={poster} src={versioned(bridge.assetUrl(card.preview), card.preview_version)} aria-label={`Preview of ${card.title}`} /> : poster ? <img src={poster} alt="" /> : <span>Making the preview…</span>}
      </div>
      <div className="clip-body">
        <div className="clip-title">
          {onTick ? <input type="checkbox" checked={ticked ?? false} onChange={(e) => onTick(e.target.checked)} aria-label={`Export ${card.title}`} /> : null}
          <h3>{card.title}</h3>
        </div>
        <div className="wrap chips">
          <ScoreDetails card={card} />
          {card.length_kind ? <Badge tone="plain" title={card.recipe ? `Picked as a ${card.length_kind} clip, edited as ${recipeLabel(card.recipe)}` : `Picked as a ${card.length_kind} clip`}>{card.length_kind === "short" ? "Short" : "Long"}{card.recipe ? ` · ${recipeLabel(card.recipe)}` : ""}</Badge> : null}
          <Badge>{card.category_label}</Badge>
          {card.doubtful_words > 0 ? (
            onChat ? (
              <button type="button" className="badge warn chip-button" title={check} aria-label={`Check captions: ${check}`} aria-pressed={chatting} onClick={onChat}>
                Check captions
              </button>
            ) : (
              <Badge tone="warn" title={check}>Check captions</Badge>
            )
          ) : null}
          {card.risky ? <Badge tone="warn" title="Something here a platform could take down">Check before posting</Badge> : null}
          {hasMature(card) ? <Badge tone="warn" title={`${card.mature!.map((range) => `${formatClock(range.start)} ${range.reason}`).join("; ")}. ${card.blur_mature ? "Blurred in the reel." : "Not blurred: the blur is off."}`}>18+</Badge> : null}
          {edited ? <Badge tone="good" title={look ? "You changed this clip in the chat. This is a quick, smaller look at it as it is now; an export is at full quality and uses your changes." : "You changed this clip in the chat. The preview here is from before; the chat shows the new one, and an export uses your changes."}>Edited in chat</Badge> : null}
          {card.exported.map((file) => (
            <Badge key={file.size} tone="good" title={file.path}>
              Exported ({file.size})
            </Badge>
          ))}
        </div>
        <p className="muted small clip-reason" title={card.reason}>{card.reason}</p>
        {card.length_note ? <p className="small" style={{ color: "var(--warn)" }}>{card.length_note}</p> : null}
        {posts.length > 0 && instagram ? (
          <div className="ig-posts" aria-label={`Instagram posts of ${card.title}`}>
            {posts.map((post) => (
              <PostLine key={post.id} post={post} onChanged={instagram.onChanged} onGone={instagram.onGone} />
            ))}
          </div>
        ) : null}
        {tab ? (
          <div className="clip-extra">
            <div className="tabs" role="tablist" aria-label={`More for ${card.title}`}>
              {tabs.map((id) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  id={`${base}-tab-${id}`}
                  aria-selected={tab === id}
                  aria-controls={`${base}-panel`}
                  tabIndex={tab === id ? 0 : -1}
                  onClick={() => setChosen(id)}
                  onKeyDown={(e) => {
                    if (e.key === "ArrowRight") move(id, 1);
                    else if (e.key === "ArrowLeft") move(id, -1);
                    else return;
                    e.preventDefault();
                  }}
                >
                  {TAB_LABELS[id]}
                </button>
              ))}
            </div>
            <div className="tab-panel" role="tabpanel" id={`${base}-panel`} aria-labelledby={`${base}-tab-${tab}`}>
              {tab === "caption" ? <Caption card={card} /> : tab === "cover" ? <Cover videoKey={videoKey} card={card} cover={cover} /> : card.song ? <Song song={card.song} title={card.title} /> : null}
            </div>
          </div>
        ) : null}
        <div className="row spread clip-foot">
          <span className="muted small">{formatClock(card.seconds)}</span>
          <div className="row" style={{ gap: 4 }}>
            {onOpen ? (
              <Button aria-label={`Open ${card.title}`} onClick={onOpen}>
                Open
              </Button>
            ) : null}
            {onPost ? (
              <Button aria-label={`Post ${card.title} to Instagram`} onClick={onPost}>
                Post to Instagram
              </Button>
            ) : null}
            {onStyle ? (
              <Button variant="plain" aria-label={`Change the style of ${card.title}`} onClick={onStyle}>
                Style
              </Button>
            ) : null}
            {onChat ? (
              <Button variant="plain" aria-pressed={chatting} aria-label={`Edit ${card.title} with chat`} onClick={onChat}>
                Edit with chat
              </Button>
            ) : null}
          </div>
        </div>
      </div>
    </article>
  );
}
