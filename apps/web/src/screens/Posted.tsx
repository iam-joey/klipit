import { useCallback, useEffect, useState } from "react";
import type { BoostPick, BoostPicks, InstagramAccount, InstagramPost, InstagramPostStats, InstagramSnapshot, Problem } from "../bridge/types";
import { useBridge, useEngineEvents } from "../context";
import { agoText, captionStart, compactCount, countText, latestReading, postedNewestFirst, totalsOf, watchText, whenText, withPost } from "../lib/instagram";
import { pickOf, sortedPosts, type PostedSort } from "../lib/boostPick";
import { toProblem } from "../lib/problem";
import { Button, Card, ErrorNotice, PageHeader } from "../ui";
import { BestToBoost, PickLine, SortToggle } from "./posted/BoostPick";
import { WhatWorks } from "./posted/WhatWorks";
import { BoostSection } from "./posted/BoostSection";
import { useBoosts, type BoostApi } from "./posted/useBoosts";

/** Instagram can take up to two days to settle its numbers: a reel younger than this with none yet is simply early. */
const EARLY = 48 * 3600;
/** The numbers are read again from the saved list this often while the screen is open (the app itself asks Instagram hourly). */
const LOOK_AGAIN = 60_000;

/** The numbers of one reading, in plain words, each only when Instagram gave it. */
export function numberWords(reading: InstagramSnapshot): string[] {
  const words: (string | null)[] = [
    reading.views !== null ? countText(reading.views, "view") : null,
    reading.reach !== null ? `${countText(reading.reach, "person", "people")} reached` : null,
    reading.likes !== null ? countText(reading.likes, "like") : null,
    reading.comments !== null ? countText(reading.comments, "comment") : null,
    reading.shares !== null ? countText(reading.shares, "share") : null,
    reading.saved !== null ? countText(reading.saved, "save") : null,
    reading.avg_watch_ms !== null ? `${watchText(reading.avg_watch_ms)} avg watch` : null,
    reading.total_watch_ms !== null ? `${watchText(reading.total_watch_ms)} watched in all` : null,
  ];
  return words.filter((word): word is string => word !== null);
}

/** The Posted screen: every reel Clipkit posted, newest first, with how it is doing. */
export function Posted() {
  const bridge = useBridge();
  const [posts, setPosts] = useState<InstagramPost[] | null>(null);
  const [stats, setStats] = useState<InstagramPostStats[]>([]);
  const [accounts, setAccounts] = useState<InstagramAccount[]>([]);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [now, setNow] = useState(() => Date.now() / 1000);
  const boost = useBoosts();
  const [picks, setPicks] = useState<BoostPicks | null>(null);
  const [sort, setSort] = useState<PostedSort>("newest");

  const fail = useCallback((thrown: unknown) => setProblem(toProblem(thrown)), []);

  const look = useCallback(async () => {
    try {
      const [found, readings, status] = await Promise.all([bridge.instagramPosts(), bridge.instagramStats(), bridge.instagramStatus()]);
      setPosts(found);
      setStats(readings);
      setAccounts(status.accounts);
      setNow(Date.now() / 1000);
    } catch (thrown) {
      fail(thrown);
    }
  }, [bridge, fail]);

  useEffect(() => {
    void look();
    const timer = setInterval(() => void look(), LOOK_AGAIN);
    return () => clearInterval(timer);
  }, [look]);

  // Which reels are worth boosting: looked at again when the numbers were read again, a reel went out, or a boost changed.
  const lastRead = Math.max(0, ...stats.map((item) => item.last_try));
  const boostsSeen = boost.boosts.map((item) => `${item.id}:${item.stage}`).join(",");
  const postsSeen = posts?.length ?? -1;
  useEffect(() => {
    let current = true;
    bridge
      .instagramBoostPicks()
      .then((answer) => current && setPicks(answer))
      .catch(() => current && setPicks(null));
    return () => {
      current = false;
    };
  }, [bridge, lastRead, boostsSeen, postsSeen]);

  // A reel that has just gone out appears at once.
  useEngineEvents((event) => {
    if (event.type === "instagram") setPosts((have) => (have ? withPost(have, event.post) : have));
  });

  async function refresh() {
    setRefreshing(true);
    setProblem(null);
    try {
      const answer = await bridge.instagramRefreshStats();
      setStats(answer.stats);
      void boost.refresh();
      setAccounts((await bridge.instagramStatus()).accounts);
      setNow(Date.now() / 1000);
    } catch (thrown) {
      fail(thrown);
    } finally {
      setRefreshing(false);
    }
  }

  async function reconnect() {
    setConnecting(true);
    setProblem(null);
    try {
      const status = await bridge.instagramConnect();
      setAccounts(status.accounts);
      await refresh();
    } catch (thrown) {
      const found = toProblem(thrown);
      if (found.code !== "cancelled") setProblem(found);
    } finally {
      setConnecting(false);
    }
  }

  if (!posts) {
    return (
      <div className="page">
        <PageHeader title="Posted">How each reel you posted from Clipkit is doing on Instagram.</PageHeader>
        {problem ? <ErrorNotice problem={problem} /> : <p className="muted">Looking at what was posted…</p>}
      </div>
    );
  }

  const posted = postedNewestFirst(posts);
  const statsOf = new Map(stats.map((item) => [item.post_id, item]));
  const readings = posted.map((post) => latestReading(statsOf.get(post.id)));
  const totals = totalsOf(readings);
  const blocked = accounts.filter((account) => account.needs_stats_reconnect && !account.needs_reconnect);
  const blockedIds = new Set(blocked.map((account) => account.ig_user_id));
  const lastLook = lastRead;
  const shown = sortedPosts(posted, picks, sort);

  return (
    <div className="page">
      <PageHeader title="Posted">How each reel you posted from Clipkit is doing on Instagram.</PageHeader>

      {blocked.length > 0 ? (
        <div className="notice" role="status">
          <div className="notice-title">Reconnect Instagram to see stats</div>
          <div>
            {blocked.map((account) => `@${account.username}`).join(", ")} {blocked.length === 1 ? "was" : "were"} connected before Clipkit could read numbers. Posting still works. Connect {blocked.length === 1 ? "it" : "them"} again to see the stats.
          </div>
          <div className="row" style={{ gap: 8, marginTop: 8 }}>
            <Button variant="primary" busy={connecting} onClick={() => void reconnect()}>
              Reconnect Instagram
            </Button>
            {connecting ? <Button onClick={() => void bridge.instagramCancelConnect()}>Stop</Button> : null}
            {connecting ? <span className="muted small">Waiting for Facebook… finish the login in your browser, and tick every Page it lists.</span> : null}
          </div>
        </div>
      ) : null}
      {problem ? <ErrorNotice problem={problem} /> : null}
      <WhatWorks version={lastLook} readings={readings.filter((reading) => reading !== null).length} />
      {posted.length > 0 && picks ? <BestToBoost picks={picks} posts={posted} onStarted={boost.put} /> : null}

      {posted.length === 0 ? (
        <Card>
          <p>Nothing has been posted yet.</p>
          <p className="muted small">When you post a clip to Instagram from Clipkit, it shows up here with its views, likes and watch time.</p>
        </Card>
      ) : (
        <>
          <Card>
            <div className="row spread posted-totals-head">
              <div className="stack" style={{ gap: 2 }}>
                <strong>{posted.length === 1 ? "1 reel posted" : `${posted.length} reels posted`}</strong>
                <span className="muted small">{lastLook > 0 ? `Checked ${agoText(lastLook, now)}. Clipkit checks every hour for two days, then once a day for a month.` : "Clipkit checks every hour for two days, then once a day for a month."}</span>
              </div>
              <Button busy={refreshing} onClick={() => void refresh()}>
                Refresh
              </Button>
            </div>
            <dl className="posted-totals" aria-label="Totals">
              {(
                [
                  ["Total views", totals.views],
                  ["Likes", totals.likes],
                  ["Comments", totals.comments],
                  ["Shares", totals.shares],
                  ["Saves", totals.saved],
                ] as const
              ).map(([label, value]) => (
                <div key={label} className="posted-total">
                  <dt className="muted small">{label}</dt>
                  <dd>{value === null ? "–" : compactCount(value)}</dd>
                </div>
              ))}
            </dl>
          </Card>

          {picks ? (
            <div className="row spread" style={{ gap: 8 }}>
              <span className="muted small">Sort the reels</span>
              <SortToggle value={sort} onChange={setSort} />
            </div>
          ) : null}
          <ul className="posted-list" aria-label="Posted reels">
            {shown.map((post) => (
              <PostedRow key={post.id} post={post} item={statsOf.get(post.id)} reading={readings[posted.indexOf(post)]} pick={pickOf(picks, post)} blocked={blockedIds.has(post.account)} now={now} connecting={connecting} onReconnect={() => void reconnect()} onProblem={fail} boost={boost} />
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

function PostedRow({ post, item, reading, pick, blocked, now, connecting, onReconnect, onProblem, boost }: { post: InstagramPost; item: InstagramPostStats | undefined; reading: InstagramSnapshot | null; pick: BoostPick | undefined; blocked: boolean; now: number; connecting: boolean; onReconnect: () => void; onProblem: (thrown: unknown) => void; boost: BoostApi }) {
  const bridge = useBridge();
  const [broken, setBroken] = useState(false);
  const at = post.posted_at ?? post.updated_at;
  const words = reading ? numberWords(reading) : [];
  return (
    <li className="posted-row">
      {item?.thumbnail_url && !broken ? <img className="posted-thumb" src={item.thumbnail_url} alt="" onError={() => setBroken(true)} /> : <span className="posted-thumb" aria-hidden />}
      <div className="posted-body stack" style={{ gap: 6 }}>
        <div className="posted-head">
          <div className="stack grow" style={{ gap: 1, minWidth: 0 }}>
            <strong className="posted-caption">{captionStart(post.caption, post.title)}</strong>
            <span className="muted small">
              @{post.username} · posted {whenText(at, now)}
            </span>
          </div>
          {post.permalink && !post.practice ? (
            <Button variant="plain" onClick={() => void bridge.openUrl(post.permalink!).catch(onProblem)}>
              Open on Instagram
            </Button>
          ) : null}
        </div>
        {words.length > 0 ? (
          <>
            <ul className="posted-numbers" aria-label="Numbers">
              {words.map((word) => (
                <li key={word}>{word}</li>
              ))}
            </ul>
            <span className="muted small">As of {agoText(reading!.taken_at, now)}</span>
          </>
        ) : blocked ? (
          <div className="row" style={{ gap: 8 }}>
            <span className="small">Reconnect Instagram to see stats</span>
            <Button disabled={connecting} onClick={onReconnect}>
              Reconnect
            </Button>
          </div>
        ) : now - at < EARLY ? (
          <span className="muted small">Stats come in a few hours after posting.</span>
        ) : item?.note ? (
          <span className="muted small">Instagram did not give the numbers: {item.note}</span>
        ) : (
          <span className="muted small">No numbers yet.</span>
        )}
        {pick ? <PickLine pick={pick} /> : null}
        <BoostSection post={post} api={boost} now={now} />
      </div>
    </li>
  );
}
