import { costLines } from "../lib/cost";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Choices, JobView, Problem, Rect, RestyleOptions, SizeOption } from "../bridge/types";
import { useBridge } from "../context";
import { findAgainWith, lastFind } from "../lib/find";
import { fixesFor } from "../lib/fixes";
import { toProblem } from "../lib/problem";
import { tookText } from "../lib/format";
import { categoriesOf, formatClock, isActive, isWaiting, neighbour, plural, visibleCards } from "../lib/results";
import { useShortcuts } from "../lib/shortcuts";
import { Button, Card, ErrorNotice, Switch } from "../ui";
import { has } from "../lib/cloud";
import { Reveal } from "../ui/web";
import { isWeb } from "../lib/platform";
import { ShortcutsDialog, ShortcutsLink } from "../ui/Shortcuts";
import { DeleteVideoDialog } from "./DeleteVideoDialog";
import { ProblemPanel } from "./ProblemPanel";
import type { ResultsTarget } from "./Home";
import { FileDrop } from "./home/FileDrop";
import { ClipCard } from "./results/ClipCard";
import type { ClipView } from "../routes";
import { ExportDialog } from "./results/ExportDialog";
import { FacecamBlock } from "./results/FacecamBlock";
import { JobPanel } from "./results/JobPanel";
import { RestyleBar } from "./results/RestyleBar";
import { RunDetails } from "./results/RunDetails";
import { Transcript } from "./results/Transcript";
import { cardOf, stepBy, toggleSound, togglePlay, videoOf } from "./results/playback";
import { useInstagramPosts } from "./results/useInstagramPosts";
import { useExportSettings } from "./results/useExportSettings";
import { useResults } from "./results/useResults";
import { musicEnabled } from "../lib/flags";

const MIN_SCORES = [0, 6, 7, 8, 9];

/**
 * The clips of one video: the steps while they are made, then the cards to tick, restyle and export. Editing one clip (the chat, the
 * Style Studio, posting it) is its own page: `onOpenClip` goes there. `onKnown` is told the video's key as soon as it is known (a video
 * opened while its link is still being fetched has none), so that the address can name it.
 */
export function Results({ target, onBack, onRestart, onOpenClip, onKnown }: { target: ResultsTarget; onBack: () => void; onRestart: (target: ResultsTarget) => void; onOpenClip?: (videoKey: string, clip: string, view?: ClipView) => void; onKnown?: (key: string) => void }) {
  const bridge = useBridge();
  const { results, job, transcript, problem, setProblem, follow, reload } = useResults(target);
  const instagram = useInstagramPosts(results?.video.key ?? null);
  const [choices, setChoices] = useState<Choices | null>(null);
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const [category, setCategory] = useState("all");
  const [minScore, setMinScore] = useState(0);
  const [exporting, setExporting] = useState(false);
  const [deleting, setDeleting] = useState(false);
  // The person has opened the results of a find that is still making its other clips.
  const [opened, setOpened] = useState(false);
  /** The clip the keyboard acts on: the one last played, clicked or moved to; the first until then. */
  const [current, setCurrent] = useState<string | null>(null);
  const [help, setHelp] = useState(false);
  const seen = useRef(new Set<string>());
  const saveTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  useEffect(() => void bridge.choices().then(setChoices, () => {}), [bridge]);
  const { songs, setSongs, hasMusicFolder, chooseMusicFolder } = useExportSettings(setProblem);

  // A card that arrives is ticked or not as the engine says; after that the person's own choice stands.
  useEffect(() => {
    if (!results) return;
    const fresh = results.clips.filter((card) => !seen.current.has(card.id));
    if (fresh.length === 0) return;
    fresh.forEach((card) => seen.current.add(card.id));
    setTicked((now) => new Set([...now, ...fresh.filter((card) => card.ticked).map((card) => card.id)]));
  }, [results]);

  const key = results?.video.key ?? null;
  const known = useRef(onKnown);
  known.current = onKnown;
  useEffect(() => {
    if (key && !target.key) known.current?.(key);
  }, [key, target.key]);
  const cards = results?.clips ?? [];
  const shown = useMemo(() => visibleCards(cards, category, minScore), [cards, category, minScore]);
  const chosen = shown.filter((card) => ticked.has(card.id));
  const active = isActive(job);
  // A find shows only its steps until its best clips have a preview; then the person opens the results, and the rest of the
  // clips are made in the background and appear as they finish.
  const waitingForBest = job?.kind === "find" && active && !opened;
  const showCards = cards.length > 0 && !waitingForBest;
  const currentId = shown.some((card) => card.id === current) ? current : (shown[0]?.id ?? null);

  /** Moves the keyboard to the next or previous clip; a clip that was playing hands over to it. */
  function moveTo(by: number) {
    const next = neighbour(shown.map((card) => card.id), currentId, by);
    if (!next || next === currentId) return;
    const wasPlaying = currentId !== null && videoOf(currentId)?.paused === false;
    setCurrent(next);
    cardOf(next)?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    if (wasPlaying) togglePlay(next);
  }
  // The studio, when open, has its own keys: this screen's are off.
  useShortcuts("clips", {
    help: () => setHelp(true),
    ...(showCards && currentId !== null
      ? {
          play: () => togglePlay(currentId),
          step: (seconds: number) => stepBy(currentId, seconds),
          sound: () => toggleSound(currentId),
          previousClip: () => moveTo(-1),
          nextClip: () => moveTo(1),
        }
      : {}),
  });

  function tick(id: string, on: boolean) {
    const next = new Set(ticked);
    if (on) next.add(id);
    else next.delete(id);
    setTicked(next);
    clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => key && void bridge.setTicks(key, [...next]).catch((thrown) => setProblem(toProblem(thrown))), 300);
  }

  async function start(make: () => Promise<JobView>) {
    try {
      follow(await make());
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  async function again(path: string) {
    try {
      const started = await bridge.findClips(findAgainWith(path));
      onRestart({ key: started.video_key, jobId: started.id });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  const failed: Problem | null = job?.state === "failed" ? (job.problem ?? { code: "unexpected", message: "Something went wrong.", fix: "Try again.", subject: null, detail: null }) : null;
  // A find that failed can be started again with the same choices (whether that helps is up to `fixesFor`).
  const retry = failed && job?.kind === "find" ? lastFind() : null;
  const title = results?.video.title ?? job?.title ?? "Your video";
  const meta = results ? [formatClock(results.video.duration), results.video.content_type === "gaming" ? "Gaming" : "Podcast", results.picked_with ? `Picked with ${results.picked_with}` : null].filter(Boolean).join(" · ") : "";
  const exportedNow = job?.kind === "export" && job.state === "done";
  const sizes: SizeOption[] = results?.sizes ?? [];

  return (
    <div className="page wide">
      <div className="row spread">
        <Button variant="plain" className="back" onClick={onBack}>
          ← Back to Home
        </Button>
        {showCards ? <ShortcutsLink onClick={() => setHelp(true)} /> : null}
      </div>
      <header className="page-header">
        <h1>{title}</h1>
        {meta ? <p className="muted">{meta}</p> : null}
        {results?.video.took_secs != null && !active ? <p className="muted small took-line">{tookText(results.video.took_secs)}</p> : null}
        {results?.picked_with?.startsWith("Opus") ? <p className="muted small">Opus uses your plan fastest.</p> : null}
        {results ? costLines(results.cost, cards.length).map((line) => <p key={line} className="muted small cost-line">{line}</p>) : null}
        {results && !active ? <RunDetails videoKey={results.video.key} /> : null}
        {results ? (
          <div className="row" style={{ gap: 10 }}>
            <Button variant="danger" disabled={active} onClick={() => setDeleting(true)}>
              Delete video…
            </Button>
            {active ? <span className="muted small">To delete this video, stop what is running first (Cancel, below).</span> : null}
          </div>
        ) : null}
      </header>

      {results?.picture_cleared && !active ? (
        <div className="notice" role="status" style={{ background: "var(--surface-sunken)", borderColor: "var(--border)" }}>
          <div className="notice-title">The downloaded video was cleared to free up space</div>
          <div>Your clips can still be played. To export a clip or change how the clips look, Clipkit has to download the video again first, which takes a few minutes. Editing a clip in the chat needs that download too, so export or change the look first.</div>
        </div>
      ) : null}

      {problem ? <ErrorNotice problem={problem} /> : null}
      {failed ? (
        <>
          <ProblemPanel problem={failed} onRetry={retry ? () => void start(() => bridge.findClips(retry)) : undefined} />
          {fixesFor(failed).includes("file") ? (
            <Card>
              <div className="stack">
                <h2>Use the video file instead</h2>
                <p className="muted small">Download the video yourself, then drop the file here to carry on.</p>
                <FileDrop onFile={(path) => void again(path)} onProblem={setProblem} />
              </div>
            </Card>
          ) : null}
        </>
      ) : null}
      {job?.state === "cancelled" ? <p className="muted">Stopped. Nothing more is being made.</p> : null}
      {job && active && waitingForBest && job.results_ready ? (
        <Card>
          <div className="row spread">
            <div className="stack" style={{ gap: 2 }}>
              <strong>Your best clips are ready</strong>
              <span className="muted small">The rest are still being made. They will appear as they finish.</span>
            </div>
            <Button variant="primary" onClick={() => setOpened(true)}>
              Open results
            </Button>
          </div>
        </Card>
      ) : null}
      {job && active ? <JobPanel job={job} background={opened && job.kind === "find"} onCancel={() => void bridge.cancelJob(job.id).catch((thrown) => setProblem(toProblem(thrown)))} /> : null}
      {results?.facecam && key ? (
        <FacecamBlock ask={results.facecam} startOpen={active || cards.length === 0} onBox={(box: Rect) => void start(() => bridge.setCamera(key, box))} onBlur={() => void start(() => bridge.setCamera(key, null))} />
      ) : null}

      {waitingForBest && !(job && isWaiting(job) && !transcript) ? <Transcript text={transcript} /> : null}

      {exportedNow && results ? (
        <div className="notice" style={{ background: "var(--good-soft)", borderColor: "var(--good)" }} role="status">
          <div className="notice-title">{has("exportFolder") ? `${plural(job.clips_done, "clip")} exported to ${results.export_folder}` : `${plural(job.clips_done, "clip")} ready to download`}</div>
          <div className="row wrap">
            {has("reveal") ? <Reveal path={results.export_folder} onProblem={setProblem} /> : null}
            {/* On the web the files stay on the server: each one is offered as a download. */}
            {isWeb() ? results.clips.flatMap((card) => card.exported.map((file) => <Reveal key={`${card.id}-${file.size}`} path={file.path} kind="file" label={`Download ${card.title} (${file.size})`} />)) : null}
          </div>
        </div>
      ) : null}

      {showCards ? (
        <>
          <div className="toolbar" aria-label="Filters">
            <label className="row">
              <span className="muted">Kind</span>
              <select className="field" value={category} onChange={(e) => setCategory(e.target.value)} aria-label="Filter by kind of clip">
                <option value="all">All</option>
                {categoriesOf(cards).map((c) => (
                  <option key={c.id} value={c.id}>{c.label}</option>
                ))}
              </select>
            </label>
            <label className="row">
              <span className="muted">Score</span>
              <select className="field" value={minScore} onChange={(e) => setMinScore(Number(e.target.value))} aria-label="Lowest score to show">
                {MIN_SCORES.map((n) => (
                  <option key={n} value={n}>{n === 0 ? "All scores" : `${n} and above`}</option>
                ))}
              </select>
            </label>
            {/* Music on or off for every clip, right here: the same as the switch in "Change the look of all clips" at the bottom. With no music
                folder there is no song to give, so turning it on asks for the folder first. */}
            {musicEnabled() ? (
              <Switch
                checked={cards.some((card) => card.music_on)}
                disabled={active}
                label="Music"
                onChange={(on) => {
                  if (on && !hasMusicFolder) chooseMusicFolder();
                  else if (key) void start(() => bridge.restyle(key, { music: on }));
                }}
              />
            ) : null}
            {/* The best few seconds first, then the clip from its start, on every clip (the engine picks the moment when a clip has none). */}
            <Switch
              checked={cards.some((card) => card.hook_on)}
              disabled={active}
              label="Hook at start"
              onChange={(on) => key && void start(() => bridge.restyle(key, { hook: on }))}
            />
            <span className="muted small grow">{plural(shown.length, "clip")} shown</span>
            {/* Not while clips are being made: the count was true when the screen was loaded, before this job started. */}
            {results && results.more_available > 0 && !active ? (
              <Button onClick={() => key && void start(() => bridge.showMore(key))}>
                Show more clips ({results.more_available})
              </Button>
            ) : null}
          </div>
          <div>
            <div className="clips">
              {shown.map((card) => (
                <ClipCard
                  key={card.id}
                  card={card}
                  videoKey={key ?? undefined}
                  ticked={ticked.has(card.id)}
                  onTick={(on) => tick(card.id, on)}
                  onOpen={onOpenClip && key ? () => onOpenClip(key, card.id) : undefined}
                  onChat={active || !onOpenClip || !key ? undefined : () => onOpenClip(key, card.id)}
                  onStyle={active || !onOpenClip || !key ? undefined : () => onOpenClip(key, card.id, "style")}
                  instagram={{ posts: instagram.posts, onChanged: instagram.changed, onGone: instagram.forget }}
                  onPost={onOpenClip && key ? () => onOpenClip(key, card.id, "post") : undefined}
                  current={current !== null && card.id === currentId}
                  onCurrent={() => setCurrent(card.id)}
                />
              ))}
            </div>
          </div>
          {shown.length === 0 ? <p className="muted">No clips match these filters.</p> : null}
          {!active ? <RestyleBar key={cards.map((c) => `${c.layout}${c.style}${c.sounds_on}${c.music_on}${c.hook_on}${c.blur_mature}`).join()} cards={cards} choices={choices} gaming={results?.video.content_type === "gaming"} hasMusicFolder={hasMusicFolder} onChooseMusicFolder={chooseMusicFolder} onApply={(changes: RestyleOptions) => key && void start(() => bridge.restyle(key, changes))} /> : null}
          <div className="export-bar">
            <span>
              <strong>{chosen.length}</strong> of {plural(shown.length, "clip")} ticked
              {active ? <span className="muted small"> · Exporting opens when all the clips are made</span> : null}
            </span>
            <Button variant="primary" large disabled={chosen.length === 0 || active} onClick={() => setExporting(true)}>
              Export selected ({chosen.length})
            </Button>
          </div>
        </>
      ) : null}
      {results && cards.length === 0 && !active && !failed && job?.state !== "cancelled" ? <p className="muted">No clips were made for this video yet.</p> : null}

      {deleting && results && key ? (
        <DeleteVideoDialog
          videoKey={key}
          title={title}
          onClose={() => setDeleting(false)}
          onDeleted={() => {
            onBack();
          }}
        />
      ) : null}

      {help ? <ShortcutsDialog screen="clips" onClose={() => setHelp(false)} /> : null}

      {exporting && results && key ? (
        <ExportDialog
          videoKey={key}
          onFolderChanged={() => void reload()}
          sizes={sizes}
          count={chosen.length}
          folder={results.export_folder}
          songs={songs}
          hasMusicFolder={hasMusicFolder}
          onChooseMusicFolder={chooseMusicFolder}
          onClose={() => setExporting(false)}
          onExport={(size, choice) => {
            setExporting(false);
            setSongs(choice);
            // The choice is kept in the settings, which is where the export reads it.
            void start(async () => {
              await bridge.saveSettings({ ...(await bridge.getSettings()), export_songs: choice });
              return bridge.exportClips(key, chosen.map((card) => card.id), size);
            });
          }}
        />
      ) : null}
    </div>
  );
}
