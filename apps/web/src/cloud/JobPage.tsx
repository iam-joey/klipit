import { useEffect, useRef, useState } from "react";
import { Link, Navigate, useParams } from "react-router-dom";
import type { Job } from "../bridge/cloudApi";
import { ordinal } from "../lib/format";
import { Badge, Button, Card, ErrorNotice, PageHeader, ProgressBar, Spinner, Tick, type TickState } from "../ui";
import { Dialog } from "../ui/Dialog";
import { trackOnce } from "./analytics";
import { ClipCard, downloadAll } from "./ClipCard";
import { CutSummary } from "./CutSummary";
import { creditsChanged } from "./credits";
import { FormError, useSubmit } from "./form";
import { paths } from "./paths";
import { ClipPosts, usePosting } from "./posting/ClipPosts";
import { askToNotify, mayAsk, notify } from "./notify";
import { useServices } from "./services";
import { useUser } from "./session";
import { active, useJob } from "./useJob";
import { clipLength, linkHelp, timeLeft } from "./words";

const STEPS: Record<string, string> = { fetch: "Get your video", transcript: "Listen to what is said", pick: "Pick the best moments", clean: "Cut filler words and pauses", broll: "Add b-roll", render: "Make the clips", finish: "Finish up", voice: "Record the voice", pictures: "Draw the pictures" };
const TICKS: Record<string, TickState> = { waiting: "todo", running: "working", done: "done", failed: "problem" };
/** What is happening while clips are made, before there is one to show. */
const NOW: Record<string, string> = { fetch: "Getting your video. A long one takes a little longer.", transcript: "Listening to every word.", pick: "Looking for the best moments.", render: "Making your first clip.", finish: "Almost done." };

/** What the browser's note says of a job that has just ended: as the email's subject does. */
function endTitle(job: Job): string {
  const whole = job.kind !== "clips";
  if (job.status === "failed") return whole ? "Your video could not be made" : "Your clips could not be made";
  if (whole) return "Your video is ready";
  return job.clips.length ? `Your clips are ready (${job.clips.length})` : "No clips were found in your video";
}

function Progress({ job, reconnecting, onCancel }: { job: Job; reconnecting: boolean; onCancel: () => void }) {
  const { emailReady } = useUser();
  const [, setAnswered] = useState(false);
  // The API emails about these two alone.
  const emailed = emailReady && !job.exported && (job.kind === "clips" || job.kind === "edit_full");
  const share = job.steps.reduce((sum, step) => sum + (step.state === "done" ? 1 : step.state === "running" ? 0.5 : 0), 0);
  const queued = job.status === "queued";
  const whole = job.kind === "edit_full";
  const one = whole || job.exported || job.kind === "faceless";
  // Clips come one by one. With the first there to be watched, the page is for it: this card says only how far the rest are.
  const first = !one && job.clips.length > 0;
  // (The picking and the making run side by side; what the person waits for first is told of first.)
  const now = !one && !queued ? NOW[job.steps.find((step) => step.state === "running")?.name ?? ""] : undefined;
  return (
    <Card>
      <div className="stack">
        <div className="row spread">
          <h2 aria-live="polite">{queued ? (job.queuePosition ? `You are ${ordinal(job.queuePosition)} in line` : "Waiting in line") : job.exported ? "Exporting your video" : whole ? "Editing your video" : one ? "Making your video" : "Making your clips"}</h2>
          <span className="muted">{timeLeft(job.etaSeconds)}</span>
        </div>
        <ProgressBar value={job.steps.length ? (share / job.steps.length) * 100 : 0} tone={queued ? "paused" : "accent"} label="Progress" />
        {first ? (
          <p role="status">
            <strong>Your first clip is ready.</strong> Watch it below while we make the rest.
          </p>
        ) : (
          <>
            {now ? <p role="status">{now} Your first clip shows here as soon as it is ready.</p> : null}
            <ol className="steps" aria-label="Steps">
              {job.steps.map((step) => (
                <li key={step.name} data-state={step.state}>
                  <Tick state={TICKS[step.state]} />
                  <span className={step.state === "waiting" ? "muted" : undefined}>{one && step.name === "render" ? "Make the video" : (STEPS[step.name] ?? step.name)}</span>
                </li>
              ))}
            </ol>
          </>
        )}
        {reconnecting ? (
          <p className="notice" role="status">
            Reconnecting… The work goes on meanwhile.
          </p>
        ) : null}
        <div className="row spread">
          <span className="muted small">You can close this page. {emailed ? "If this takes a while, we email you when it is done." : "It will be here when you come back."}</span>
          {mayAsk() ? <Button onClick={() => void askToNotify().then(() => setAnswered(true))}>Notify me here</Button> : null}
          <Button onClick={onCancel}>Cancel</Button>
        </div>
      </div>
    </Card>
  );
}

/** Why an edited video is shorter than its recording, and what was paid for. */
function cutShortNote({ kept, of }: { kept: number; of: number }): string {
  const seconds = Math.round(kept);
  const [part, it] = seconds === 1 ? ["that 1 second", "it"] : seconds < 60 ? [`those ${seconds} seconds`, "them"] : ["that part", "it"];
  return `Your recording had picture for only ${clipLength(kept)} of ${clipLength(of)}, so we edited ${part}. You paid for ${it}, plus at least what turning the whole recording into text cost.`;
}

function JobView({ jobId }: { jobId: string }) {
  const { api } = useServices();
  const user = useUser();
  const { job, problem, reconnecting, refresh } = useJob(jobId);
  const [asking, setAsking] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const posting = usePosting(jobId);
  const cancel = useSubmit(async () => {
    await api.cancelJob(jobId);
    setAsking(false);
    creditsChanged();
    refresh();
  });

  // A tab left behind others says when its job has ended.
  const wasRunning = useRef(false);
  useEffect(() => {
    if (!job) return;
    if (active(job.status)) wasRunning.current = true;
    else if (wasRunning.current) {
      wasRunning.current = false;
      if (job.status !== "canceled" && job.kind !== "faceless_script") notify(endTitle(job), jobId);
    }
  }, [job, jobId]);

  const hasClips = (job?.clips.length ?? 0) > 0;
  useEffect(() => {
    if (hasClips) trackOnce(jobId, "first_clip_seen");
  }, [hasClips, jobId]);

  if (!job) {
    return (
      <div className="page wide">
        <PageHeader title="Your video" />
        {problem ? (
          <>
            <FormError problem={problem} />
            <Link to={paths.home}>Go to Home</Link>
          </>
        ) : (
          <>
            <Spinner />
            {reconnecting ? <p role="status">Reconnecting…</p> : null}
          </>
        )}
      </div>
    );
  }

  const running = active(job.status);
  // A script job has a page of its own.
  if (job.kind === "faceless_script") return <Navigate to={paths.script(jobId)} replace />;
  // "Edit my video" and a video from an idea: one video, not clips.
  const whole = job.kind === "edit_full";
  const faceless = job.kind === "faceless";
  const one = whole || faceless || job.exported === true;
  const another = faceless && user.faceless ? paths.faceless : paths.home;
  return (
    <div className="page wide">
      <PageHeader title={job.title ?? "Your video"} />
      {/* Inline, so that on a narrow screen the words wrap after the mark rather than squeeze it. */}
      {faceless ? (
        <p>
          <Badge tone="plain">Made with AI</Badge> <span className="muted small">The voice and the pictures are made by AI. When you post it, turn on the app’s own AI label too.</span>
        </p>
      ) : null}
      {problem ? <ErrorNotice problem={problem} /> : null}
      {running ? <Progress job={job} reconnecting={reconnecting} onCancel={() => setAsking(true)} /> : null}
      {job.status === "failed" ? (
        <>
          <ErrorNotice problem={{ code: job.error?.code ?? "job_failed", message: job.error?.message ?? (job.exported ? "This video could not be exported." : whole ? "This video could not be edited." : faceless ? "This video could not be made." : "This video could not be made into clips."), fix: linkHelp(job.error?.code).fix ?? job.error?.fix ?? "Try it again, or try another video.", subject: null, detail: null }} />
          <div>
            <Link className="btn primary large" to={another}>
              {linkHelp(job.error?.code).byFile ? "Upload the video file" : job.error?.code === "our_fault" ? "Try again" : "Try another video"}
            </Link>
          </div>
        </>
      ) : null}
      {job.status === "canceled" ? (
        <>
          <div className="notice" role="status">
            You canceled this video.
          </div>
          <Link to={another}>Make another</Link>
        </>
      ) : null}
      {whole && !job.exported && job.editable && job.status === "done" ? <CutSummary jobId={jobId} /> : null}
      {job.clips.length > 0 ? (
        <section className="stack">
          <div className="row spread">
            <h2>{one ? "Your video" : `${job.clips.length} ${job.clips.length === 1 ? "clip" : "clips"}${running ? " so far" : ""}`}</h2>
            {!running && job.clips.length > 1 ? (
              <Button
                busy={saving}
                onClick={() => {
                  setSaving(true);
                  setSaved(true);
                  void downloadAll(job.clips).finally(() => setSaving(false));
                }}
              >
                Download all
              </Button>
            ) : null}
          </div>
          {saved ? (
            <p className="muted small" role="status">
              If your browser asks, allow it to save several files. If some are missing, use Download on each clip.
            </p>
          ) : null}
          {job.cutShort ? <p className="notice">{cutShortNote(job.cutShort)}</p> : null}
          {job.noBroll ? <p className="notice">We couldn't find B-roll that matched, so none was added. You weren't charged for it.</p> : null}
          {job.status === "done" ? <p className="muted">{one ? `It is ready. Download it${job.editable ? ", or open it in the editor to change the words, the cuts or the graphics" : ""}.` : `Download the ones you like${job.editable ? ", or open one in the editor to change it" : ""}.`}</p> : null}
          <ul className={one ? "clip-grid one" : "clip-grid"}>
            {job.clips.map((clip) => (
              <ClipCard key={clip.n} jobId={jobId} clip={clip} editable={job.editable} editLabel={whole ? "Open in editor" : undefined} only={one} onStale={refresh}>
                {posting ? <ClipPosts jobId={jobId} clip={clip} aiMade={faceless} posting={posting} /> : null}
              </ClipCard>
            ))}
          </ul>
        </section>
      ) : job.status === "done" ? (
        <p>
          {one ? "No video was made." : "No clips were found in this video."} <Link to={another}>Try another one</Link>.
        </p>
      ) : null}
      {posting?.problem ? <ErrorNotice problem={posting.problem} /> : null}
      {asking && running ? (
        <Dialog title={job.exported ? "Stop exporting?" : whole ? "Stop editing?" : faceless ? "Stop making this video?" : "Stop making clips?"} onClose={() => setAsking(false)}>
          <p>The work on this video stops.</p>
          <FormError problem={cancel.problem} />
          <div className="dialog-actions">
            <Button onClick={() => setAsking(false)}>Keep going</Button>
            <Button variant="danger" busy={cancel.busy} onClick={() => void cancel.submit()}>
              Stop
            </Button>
          </div>
        </Dialog>
      ) : null}
    </div>
  );
}

export function JobPage() {
  const { id = "" } = useParams();
  // Another job is another page, with nothing kept from this one.
  return <JobView key={id} jobId={id} />;
}
