import { useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";
import type { ClipListing, InstagramPost, Problem } from "../bridge/types";
import { useBridge } from "../context";
import { arranged, clipKey, postedClips, type ClipSort } from "../lib/myClips";
import { toProblem } from "../lib/problem";
import { plural, relativeDate } from "../lib/results";
import { Badge, ErrorNotice, PageHeader, Switch } from "../ui";
import { clipPath, paths } from "../routes";

const SORTS: [ClipSort, string][] = [["best", "Best"], ["newest", "Newest"]];

/** Every clip of every video in one list, the best or the newest first, with the ones not posted yet one switch away. */
export function MyClips() {
  const bridge = useBridge();
  const [clips, setClips] = useState<ClipListing[] | null>(null);
  const [posts, setPosts] = useState<InstagramPost[]>([]);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [sort, setSort] = useState<ClipSort>("best");
  const [notPosted, setNotPosted] = useState(false);

  useEffect(() => {
    void bridge.listClips().then(setClips, (thrown) => setProblem(toProblem(thrown)));
    // Without Instagram set up there are simply no posts: that is not a problem here.
    void bridge.instagramPosts().then(setPosts, () => {});
  }, [bridge]);

  const posted = useMemo(() => postedClips(posts), [posts]);
  const shown = useMemo(() => (clips ? arranged(clips, sort, notPosted, posted) : []), [clips, sort, notPosted, posted]);

  return (
    <div className="page wide">
      <PageHeader title="My clips">Every clip from every video, in one place.</PageHeader>
      {problem ? <ErrorNotice problem={problem} /> : null}
      {clips && clips.length > 0 ? (
        <div className="toolbar" aria-label="Filters">
          <div className="segmented" role="group" aria-label="Order">
            {SORTS.map(([id, label]) => (
              <button key={id} type="button" aria-pressed={sort === id} onClick={() => setSort(id)}>
                {label}
              </button>
            ))}
          </div>
          <span className="row">
            <Switch checked={notPosted} label="Not posted yet" onChange={setNotPosted} />
            <span className="muted" aria-hidden>Not posted yet</span>
          </span>
          <span className="muted small grow">{plural(shown.length, "clip")} shown</span>
        </div>
      ) : null}
      {clips && clips.length === 0 ? (
        <p className="muted">
          No clips yet. <Link to={paths.home}>Find clips in a video</Link> and they will be listed here.
        </p>
      ) : null}
      {clips && clips.length > 0 && shown.length === 0 ? <p className="muted">Every clip has been posted.</p> : null}
      <ul className="stack" style={{ gap: 8, listStyle: "none", padding: 0 }} aria-label="Clips">
        {shown.map((clip) => (
          <li key={clipKey(clip)}>
            <Link className="video-row" to={clipPath(clip.video_key, clip.id)} aria-label={clip.title}>
              {clip.poster ? <img className="poster wide" src={bridge.assetUrl(clip.poster)} alt="" /> : <span className="poster wide" />}
              <span className="grow stack" style={{ gap: 2 }}>
                <strong>{clip.title}</strong>
                <span className="muted small">
                  {clip.video_title} · {relativeDate(clip.video_updated_at)}
                </span>
              </span>
              {posted.has(clipKey(clip)) ? <Badge tone="good">Posted</Badge> : clip.exported > 0 ? <Badge tone="plain">Exported</Badge> : null}
              <Badge>{`${clip.shown.toFixed(1)} · ${clip.label}`}</Badge>
            </Link>
          </li>
        ))}
      </ul>
    </div>
  );
}
