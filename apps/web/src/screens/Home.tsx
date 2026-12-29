import { useCallback, useEffect, useState } from "react";
import type { Choices, ContentType, JobView, Problem, VideoSummary } from "../bridge/types";
import { useBridge } from "../context";
import { isCloud } from "../lib/cloud";
import { creditsText, refreshCredits, useCreditsView } from "../lib/credits";
import { buildOptions, emptyForm, kindOf, rememberFind, type FindForm } from "../lib/find";
import { toProblem } from "../lib/problem";
import { APP_NAME } from "../lib/steps";
import { Button, Card, PageHeader } from "../ui";
import { ProblemPanel } from "./ProblemPanel";
import { FileDrop } from "./home/FileDrop";
import { MoreOptions } from "./home/MoreOptions";
import { MyStyleLine } from "./home/MyStyleLine";
import { JobList, useJobLine } from "./home/JobList";
import { PastVideos } from "./home/PastVideos";

export interface ResultsTarget {
  key: string | null;
  jobId: number | null;
}

const targetOf = (job: JobView): ResultsTarget => ({ key: job.video_key, jobId: job.id });

const COUNTS: [FindForm["count"], string][] = [["auto", "Auto"], ["3", "3"], ["5", "5"], ["10", "10"], ["all", "All"]];
const LENGTHS: [FindForm["lengths"], string][] = [["both", "Both"], ["short", "Short"], ["long", "Long"]];
const EDIT_STYLES: [FindForm["editStyle"], string][] = [[null, "Mix"], ["punch", "Punch"], ["title_bar", "Title bar"], ["dark_one_word", "Dark one-word"]];
const looksLikeVideo = (text: string) => /^https?:\/\/\S+/.test(text.trim()) || text.trim().startsWith("/");

/** The main screen: a link or a file, one button, and the videos made before. */
export function Home({ onOpen, startKind = null }: { onOpen: (target: ResultsTarget) => void; /** The kind of video the person said they make, which the kind buttons start on (null: Auto). */ startKind?: ContentType | null }) {
  const bridge = useBridge();
  const [form, setForm] = useState<FindForm>(() => ({ ...emptyForm(), contentType: startKind ?? "auto" }));
  const [choices, setChoices] = useState<Choices | null>(null);
  const [videos, setVideos] = useState<VideoSummary[] | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const set = (patch: Partial<FindForm>) => setForm((now) => ({ ...now, ...patch }));
  const reloadVideos = useCallback(() => void bridge.listVideos().then(setVideos, () => {}), [bridge]);
  const jobs = useJobLine(setProblem, reloadVideos);

  useEffect(() => {
    const fail = (thrown: unknown) => setProblem(toProblem(thrown));
    void bridge.getSettings().then((s) => set({ soundsOn: s.sounds_on, soundsVolume: s.sounds_volume, swears: s.swears }), fail);
    void bridge.choices().then(setChoices, fail);
    void bridge.listVideos().then(setVideos, fail);
  }, [bridge]);

  useEffect(() => {
    if (!looksLikeVideo(form.input)) return set({ guessed: null });
    const wait = setTimeout(() => void bridge.guessType(form.input.trim()).then((guess) => set({ guessed: guess }), () => {}), 350);
    return () => clearTimeout(wait);
  }, [bridge, form.input]);

  // Cloud: what the job would cost, on the button. Looked up a moment after the person stops typing, since it may ask the site how long the video is.
  const cloud = isCloud();
  const [estimate, setEstimate] = useState<{ credits: number; approximate: boolean } | null>(null);
  const credits = useCreditsView();
  const outOfCredits = cloud && credits !== null && credits.balance <= 0;
  const built = buildOptions(form);
  const optionsKey = "options" in built ? JSON.stringify(built.options) : null;
  useEffect(() => {
    if (!cloud || optionsKey === null || !looksLikeVideo(form.input)) return setEstimate(null);
    let current = true;
    const wait = setTimeout(
      () => void bridge.estimateJob(JSON.parse(optionsKey)).then((got) => current && setEstimate(got.credits > 0 ? { credits: got.credits, approximate: got.approximate } : null), () => current && setEstimate(null)),
      500,
    );
    return () => {
      current = false;
      clearTimeout(wait);
    };
  }, [bridge, cloud, optionsKey, form.input]);

  async function find() {
    const built = buildOptions(form);
    if ("problem" in built) return setProblem(built.problem);
    setProblem(null);
    setBusy(true);
    try {
      rememberFind(built.options);
      const job = await bridge.findClips(built.options);
      onOpen(targetOf(job));
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      void refreshCredits();
      setBusy(false);
    }
  }

  const chooseType = (contentType: ContentType | "auto") => set({ contentType });

  return (
    <div className="page wide">
      <PageHeader title="Home">Paste a video link, press one button, and {APP_NAME} finds the clips worth posting.</PageHeader>
      <JobList jobs={jobs} onOpen={(job) => onOpen(targetOf(job))} />
      <Card>
        <div className="stack" style={{ gap: 16 }}>
          <label className="labelled">
            <span>Video link</span>
            <input className="field" style={{ minHeight: 40, fontSize: 15 }} placeholder="Paste a YouTube, Twitch or Kick link" value={form.input} onChange={(e) => set({ input: e.target.value })} onKeyDown={(e) => e.key === "Enter" && void find()} aria-label="Video link" />
          </label>
          <FileDrop onFile={(input) => set({ input })} onProblem={setProblem} />
          <div className="row" style={{ flexWrap: "wrap", gap: 20 }}>
            <div className="labelled">
              <span>What kind of video is it?</span>
              <div className="segmented" role="group" aria-label="Kind of video">
                {(["auto", "podcast", "gaming"] as const).map((type) => (
                  <button key={type} type="button" aria-pressed={form.contentType === type} onClick={() => chooseType(type)}>
                    {type === "auto" ? "Auto" : type === "podcast" ? "Podcast" : "Gaming"}
                  </button>
                ))}
              </div>
              {form.contentType === "auto" && form.guessed ? <span className="muted small">Looks like {form.guessed === "gaming" ? "gaming" : "a podcast"}</span> : null}
            </div>
            <div className="labelled">
              <span>How many clips</span>
              <div className="segmented" role="group" aria-label="How many clips">
                {COUNTS.map(([id, label]) => (
                  <button key={id} type="button" aria-pressed={form.count === id} onClick={() => set({ count: id })}>
                    {label}
                  </button>
                ))}
              </div>
            </div>
            {kindOf(form) === "podcast" ? (
              <>
                <div className="labelled">
                  <span>Clip length</span>
                  <div className="segmented" role="group" aria-label="Clip length" title="Short clips are 15-25 seconds, long clips 35-60 seconds">
                    {LENGTHS.map(([id, label]) => (
                      <button key={id} type="button" aria-pressed={form.lengths === id} onClick={() => set({ lengths: id })}>
                        {label}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="labelled">
                  <span>Edit style</span>
                  <div className="segmented" role="group" aria-label="Edit style" title="Mix gives short clips the Punch style and long clips the Title bar style">
                    {EDIT_STYLES.map(([id, label]) => (
                      <button key={id ?? "mix"} type="button" aria-pressed={form.editStyle === id} onClick={() => set({ editStyle: id })}>
                        {label}
                      </button>
                    ))}
                  </div>
                </div>
              </>
            ) : null}
          </div>
          <MyStyleLine form={form} onProblem={setProblem} />
          <div>
            <button type="button" className="link small" aria-expanded={more} onClick={() => setMore(!more)}>
              {more ? "Fewer options" : "More options"}
            </button>
          </div>
          {more ? <MoreOptions form={form} set={set} choices={choices} /> : null}
          {problem ? <ProblemPanel problem={problem} /> : null}
          <div className="row">
            <Button variant="primary" large busy={busy} disabled={!form.input.trim() || outOfCredits} onClick={() => void find()}>
              Find clips{estimate ? ` · ${estimate.approximate ? "about " : "~"}${creditsText(estimate.credits)}` : ""}
            </Button>
            {outOfCredits ? <span className="muted small" role="status">You are out of credits. Your finished clips are still here.</span> : null}
          </div>
        </div>
      </Card>
      <section className="stack">
        <h2>Past videos</h2>
        {videos ? <PastVideos videos={videos.filter((video) => !jobs.some((job) => job.video_key === video.key))} onOpen={(key) => onOpen({ key, jobId: null })} onDeleted={reloadVideos} /> : null}
      </section>
    </div>
  );
}
