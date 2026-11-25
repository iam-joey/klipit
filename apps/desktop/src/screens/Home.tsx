import { useEffect, useRef, useState } from "react";
import type { Choices, ContentType, JobView, Problem, VideoSummary } from "../bridge/types";
import { useBridge } from "../context";
import { buildOptions, emptyForm, rememberFind, type FindForm } from "../lib/find";
import { toProblem } from "../lib/problem";
import { APP_NAME } from "../lib/steps";
import { Button, Card, ErrorNotice, PageHeader } from "../ui";
import { FileDrop } from "./home/FileDrop";
import { MoreOptions } from "./home/MoreOptions";
import { PastVideos } from "./home/PastVideos";

export interface ResultsTarget {
  key: string | null;
  jobId: number | null;
}

const targetOf = (job: JobView): ResultsTarget => ({ key: job.video_key, jobId: job.id });

const COUNTS: [FindForm["count"], string][] = [["auto", "Auto"], ["3", "3"], ["5", "5"], ["10", "10"], ["all", "All"]];
const LENGTHS: [FindForm["lengths"], string][] = [["both", "Both"], ["short", "Short"], ["long", "Long"]];
const EDIT_STYLES: [FindForm["editStyle"], string][] = [["mix", "Mix"], ["punch", "Punch"], ["title_bar", "Title bar"], ["dark_one_word", "Dark one-word"]];
const looksLikeVideo = (text: string) => /^https?:\/\/\S+/.test(text.trim()) || text.trim().startsWith("/");

/** The main screen: a link or a file, one button, and the videos made before. */
export function Home({ onOpen }: { onOpen: (target: ResultsTarget) => void }) {
  const bridge = useBridge();
  const [form, setForm] = useState<FindForm>(emptyForm());
  const [choices, setChoices] = useState<Choices | null>(null);
  const [videos, setVideos] = useState<VideoSummary[] | null>(null);
  const [running, setRunning] = useState<JobView | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  // Once the person has chosen Podcast or Gaming themselves, the app's guess stops changing it.
  const touchedType = useRef(false);
  const set = (patch: Partial<FindForm>) => setForm((now) => ({ ...now, ...patch }));

  useEffect(() => {
    const fail = (thrown: unknown) => setProblem(toProblem(thrown));
    void bridge.getSettings().then((s) => set({ soundsOn: s.sounds_on, soundsVolume: s.sounds_volume, swears: s.swears }), fail);
    void bridge.choices().then(setChoices, fail);
    void bridge.listVideos().then(setVideos, fail);
    void bridge.currentJob().then(setRunning, fail);
  }, [bridge]);

  useEffect(() => {
    if (touchedType.current || !looksLikeVideo(form.input)) return;
    const wait = setTimeout(() => void bridge.guessType(form.input.trim()).then((guess) => !touchedType.current && set({ contentType: guess }), () => {}), 350);
    return () => clearTimeout(wait);
  }, [bridge, form.input]);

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
      setBusy(false);
    }
  }

  const chooseType = (contentType: ContentType) => {
    touchedType.current = true;
    set({ contentType });
  };

  return (
    <div className="page wide">
      <PageHeader title="Home">Paste a video link, press one button, and {APP_NAME} finds the clips worth posting.</PageHeader>
      {running ? (
        <Card>
          <div className="row spread">
            <div className="stack" style={{ gap: 2 }}>
              <strong>A video is being made</strong>
              <span className="muted small">{running.title ?? "It is getting started"}</span>
            </div>
            <Button variant="primary" onClick={() => onOpen(targetOf(running))}>See progress</Button>
          </div>
        </Card>
      ) : null}
      <Card>
        <div className="stack" style={{ gap: 16 }}>
          <label className="labelled">
            <span>Video link</span>
            <input className="field" style={{ minHeight: 40, fontSize: 15 }} placeholder="Paste a YouTube or Twitch link" value={form.input} onChange={(e) => set({ input: e.target.value })} onKeyDown={(e) => e.key === "Enter" && void find()} aria-label="Video link" />
          </label>
          <FileDrop onFile={(input) => set({ input })} onProblem={setProblem} />
          <div className="row" style={{ flexWrap: "wrap", gap: 20 }}>
            <div className="labelled">
              <span>What kind of video is it?</span>
              <div className="segmented" role="group" aria-label="Kind of video">
                {(["podcast", "gaming"] as const).map((type) => (
                  <button key={type} type="button" aria-pressed={form.contentType === type} onClick={() => chooseType(type)}>
                    {type === "podcast" ? "Podcast" : "Gaming"}
                  </button>
                ))}
              </div>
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
            {form.contentType === "podcast" ? (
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
                      <button key={id} type="button" aria-pressed={form.editStyle === id} onClick={() => set({ editStyle: id })}>
                        {label}
                      </button>
                    ))}
                  </div>
                </div>
              </>
            ) : null}
          </div>
          <div>
            <button type="button" className="link small" aria-expanded={more} onClick={() => setMore(!more)}>
              {more ? "Fewer options" : "More options"}
            </button>
          </div>
          {more ? <MoreOptions form={form} set={set} choices={choices} /> : null}
          {problem ? <ErrorNotice problem={problem} /> : null}
          <div className="row">
            <Button variant="primary" large busy={busy} disabled={!form.input.trim()} onClick={() => void find()}>
              Find clips
            </Button>
          </div>
        </div>
      </Card>
      <section className="stack">
        <h2>Past videos</h2>
        {videos ? <PastVideos videos={videos} onOpen={(key) => onOpen({ key, jobId: null })} /> : null}
      </section>
    </div>
  );
}
