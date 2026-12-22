import { useEffect, useState } from "react";
import type { Card, InstagramAccount, InstagramPost, InstagramStatus, Problem } from "../../bridge/types";
import { useBridge, useOpenSettings } from "../../context";
import { CAPTION_LIMIT, SOON, localValue, secondsOf } from "../../lib/instagram";
import { versioned } from "../../lib/platform";
import { toProblem } from "../../lib/problem";
import { Button, ErrorNotice, Switch } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { Avatar } from "../InstagramCard";

const LAST_ACCOUNTS = "clipkit.instagram.accounts";

/** The accounts ticked last time, when the browser lets it be remembered. */
function remembered(): string[] {
  try {
    const found: unknown = JSON.parse(localStorage.getItem(LAST_ACCOUNTS) ?? "[]");
    return Array.isArray(found) ? found.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}

function remember(ids: string[]) {
  try {
    localStorage.setItem(LAST_ACCOUNTS, JSON.stringify(ids));
  } catch {
    // Not remembering is fine.
  }
}

/** An hour from now, on the quarter hour, for the "Post at" box to start from. */
function anHourOn(): string {
  const at = Math.ceil((Date.now() / 1000 + 3600) / 900) * 900;
  return localValue(at);
}

/**
 * Post one clip to Instagram: which accounts, the caption, the cover, whether it also goes to the Feed, and now or at a time. Posting exports the
 * clip at full quality first (what the Export button makes), then uploads it from this Mac; the clip's card shows each step.
 */
export function PostDialog({ videoKey, card, onQueued, onClose }: { videoKey: string; card: Card; onQueued: (posts: InstagramPost[]) => void; onClose: () => void }) {
  const bridge = useBridge();
  const openSettings = useOpenSettings();
  const [status, setStatus] = useState<InstagramStatus | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [caption, setCaption] = useState(card.post ?? "");
  const [feed, setFeed] = useState(true);
  const [later, setLater] = useState(false);
  const [at, setAt] = useState(anHourOn);
  const [mine, setMine] = useState<{ path: string; url: string } | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let current = true;
    bridge.instagramStatus().then(
      (found) => {
        if (!current) return;
        setStatus(found);
        const usable = found.accounts.filter((account) => !account.needs_reconnect).map((account) => account.ig_user_id);
        const before = remembered().filter((id) => usable.includes(id));
        setChosen(before.length > 0 ? before : usable.length === 1 ? usable : []);
      },
      (thrown) => current && setProblem(toProblem(thrown)),
    );
    return () => {
      current = false;
    };
  }, [bridge]);

  // The clip's cover: made already for most cards; otherwise made now (the card asks for it too, and the engine makes it once).
  const [made, setMade] = useState<string | null>(null);
  useEffect(() => {
    if (card.cover) return;
    let current = true;
    bridge.makeCover(videoKey, card.id).then((file) => current && setMade(file), () => {});
    return () => {
      current = false;
    };
  }, [bridge, videoKey, card.id, card.cover]);
  const coverFile = card.cover ?? made;
  const accounts = status?.accounts ?? [];
  const cover = mine?.url ?? (coverFile ? versioned(bridge.assetUrl(coverFile), card.cover_version ?? 0) : null);
  const length = [...caption].length;
  const seconds = later ? secondsOf(at) : null;
  const tooSoon = later && (seconds === null || seconds < Date.now() / 1000 + SOON);
  const ready = chosen.length > 0 && length <= CAPTION_LIMIT && !tooSoon;

  function toggle(account: InstagramAccount) {
    setChosen((now) => (now.includes(account.ig_user_id) ? now.filter((id) => id !== account.ig_user_id) : [...now, account.ig_user_id]));
  }

  async function chooseCover() {
    try {
      const path = await bridge.chooseImage();
      if (path) setMine({ path, url: await bridge.showPicture(path) });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  async function post() {
    setBusy(true);
    setProblem(null);
    try {
      const made = await bridge.instagramPost({
        video_key: videoKey,
        clip_id: card.id,
        title: card.title,
        accounts: chosen,
        caption,
        cover: mine?.path ?? null,
        share_to_feed: feed,
        post_at: later ? seconds : null,
      });
      remember(chosen);
      onQueued(made);
      onClose();
    } catch (thrown) {
      setProblem(toProblem(thrown));
      setBusy(false);
    }
  }

  // Nothing is connected: say so, and where to connect.
  if (status && accounts.length === 0) {
    return (
      <Dialog title="Post to Instagram" onClose={onClose}>
        <p>Connect Instagram in Settings first.</p>
        <p className="muted small">You do it once: Settings → Instagram has the four steps and a Connect button. After that, every clip can be posted from here.</p>
        <div className="dialog-actions">
          <Button onClick={onClose}>Close</Button>
          {openSettings ? (
            <Button variant="primary" onClick={() => { onClose(); openSettings(); }}>
              Open Settings
            </Button>
          ) : null}
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog title={`Post “${card.title}” to Instagram`} onClose={onClose} wide>
      {status?.practice ? (
        <div className="notice" role="status">
          <div className="notice-title">Practice mode</div>
          <div>Nothing here is really posted.</div>
        </div>
      ) : null}

      <div className="ig-section" role="group" aria-label="Accounts">
        <strong>Post to</strong>
        {!status ? <p className="muted small">Looking at your accounts…</p> : null}
        {accounts.map((account) => (
          <label key={account.ig_user_id} className="ig-pick">
            <input type="checkbox" checked={chosen.includes(account.ig_user_id)} disabled={account.needs_reconnect} onChange={() => toggle(account)} aria-label={`@${account.username}`} />
            <Avatar account={account} />
            <span className="stack grow" style={{ gap: 0 }}>
              <strong>@{account.username}</strong>
              <span className="muted small">{account.needs_reconnect ? "Its login stopped working: reconnect it in Settings → Instagram." : account.page_name}</span>
            </span>
          </label>
        ))}
        {accounts.length > 1 ? <span className="muted small">Pick one or several. Each gets its own post, and its own line on the clip.</span> : null}
      </div>

      <div className="ig-section">
        <label htmlFor="ig-caption">
          <strong>Caption</strong>
        </label>
        <textarea id="ig-caption" className="field ig-caption" value={caption} onChange={(event) => setCaption(event.target.value)} aria-label="Caption" />
        <span className="small" style={{ color: length > CAPTION_LIMIT ? "var(--bad)" : "var(--text-2)" }}>
          {length} / {CAPTION_LIMIT}
          {length > CAPTION_LIMIT ? ": Instagram takes at most this many characters." : card.post ? "" : ". The clip has no written caption yet; type one here."}
        </span>
      </div>

      <div className="ig-section" role="group" aria-label="Cover">
        <strong>Cover</strong>
        <div className="row" style={{ alignItems: "flex-start", gap: 12 }}>
          <div className="ig-cover">{cover ? <img src={cover} alt={`Cover for ${card.title}`} /> : <span>Making the cover…</span>}</div>
          <div className="stack grow" style={{ gap: 6 }}>
            <p className="muted small">
              {mine ? "Your picture will be the cover." : "The clip’s own cover picture will be the cover."} Clipkit puts it on your Facebook Page as a hidden photo (it is never published there), gives its address to Instagram, and deletes it afterwards. If that does not work, a frame of the video is the cover, and the clip’s line says so.
            </p>
            <div className="row" style={{ gap: 8 }}>
              <Button onClick={() => void chooseCover()}>Choose another picture…</Button>
              {mine ? (
                <Button variant="plain" onClick={() => setMine(null)}>
                  Use the clip’s cover
                </Button>
              ) : null}
            </div>
          </div>
        </div>
      </div>

      <div className="row spread">
        <div className="stack" style={{ gap: 0 }}>
          <strong>Share to feed</strong>
          <span className="muted small">Also show the Reel on your profile’s feed, not only in the Reels tab.</span>
        </div>
        <Switch checked={feed} onChange={setFeed} label="Share to feed" />
      </div>

      <div className="ig-section" role="group" aria-label="When">
        <strong>When</strong>
        <div className="segmented" style={{ alignSelf: "flex-start" }} role="group" aria-label="When to post">
          <button type="button" aria-pressed={!later} onClick={() => setLater(false)}>
            Post now
          </button>
          <button type="button" aria-pressed={later} onClick={() => setLater(true)}>
            Post at
          </button>
        </div>
        {later ? (
          <>
            <input type="datetime-local" className="field" aria-label="Post at" style={{ alignSelf: "flex-start" }} value={at} onChange={(event) => setAt(event.target.value)} />
            {tooSoon ? <span className="small" style={{ color: "var(--bad)" }}>Choose a time at least a minute ahead.</span> : null}
            <div className="notice" role="note" style={{ background: "var(--surface-sunken)", borderColor: "var(--border)" }}>
              <div className="notice-title">Clipkit sends it at that time, so it has to be open</div>
              <div className="small">Instagram has no way to post later by itself. Clipkit keeps this post in a saved list and sends it when the time comes, while Clipkit is open and the Mac is awake. If Clipkit was closed at that time, the post goes out the next time you open it, and the clip says so.</div>
            </div>
          </>
        ) : null}
      </div>

      <p className="muted small">First the clip is exported at full quality, the way it looks now (a copy stays in your export folder), then it is uploaded from this Mac. The clip’s card shows each step.</p>

      {problem ? <ErrorNotice problem={problem} /> : null}
      <div className="dialog-actions">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" busy={busy} disabled={!ready || !status} onClick={() => void post()}>
          {later ? "Schedule post" : chosen.length > 1 ? `Post to ${chosen.length} accounts` : "Post"}
        </Button>
      </div>
    </Dialog>
  );
}
