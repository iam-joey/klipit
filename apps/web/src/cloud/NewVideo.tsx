// The top of Home: the two things most people come for. Upload a video, which is edited as a whole where editing is on ("Edit my video") or else made
// into clips, and paste a YouTube link, which is made into clips. Each says what it will cost before anything starts.

import { useEffect, useRef, useState, type DragEvent, type FormEvent, type RefObject } from "react";
import { Link, useNavigate } from "react-router-dom";
import type { AutoEdit, Estimate, JobKind, JobRequest } from "../bridge/cloudApi";
import { VIDEO_ACCEPT } from "../bridge/cloudUpload";
import type { Problem } from "../bridge/types";
import { creditsText } from "../lib/credits";
import { toProblem } from "../lib/problem";
import { Button, Card, Spinner } from "../ui";
import { track } from "./analytics";
import { creditsChanged, editMinutes, useCreditBalance } from "./credits";
import { FormError } from "./form";
import { askToNotifyOnce } from "./notify";
import { paths } from "./paths";
import { useServices } from "./services";
import { useUser } from "./session";
import { StyleChoice } from "./StyleChoice";
import { UploadPanel } from "./UploadPanel";
import { MOST_FILES, useUploads } from "./uploads";
import { clipLength, linkHelp, notALink, takes, youtubeLink } from "./words";

const MOST_CLIPS = [5, 10, 20, 30];
const KINDS: [JobKind, string][] = [["edit_full", "Edit my video"], ["clips", "Clips"]];
const STRENGTHS: [AutoEdit["strength"], string][] = [["light", "Light"], ["normal", "Normal"], ["strong", "Strong"]];
const FORMATS: [AutoEdit["format"], string][] = [["9:16", "Tall (9:16)"], ["16:9", "Wide (16:9)"]];
const ON_OFF: ["on" | "off", string][] = [["on", "On"], ["off", "Off"]];

export function Segmented<T extends string | number>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange: (value: T) => void }) {
  return (
    <div className="labelled">
      <span>{label}</span>
      <div className="segmented" role="group" aria-label={label}>
        {options.map(([option, words]) => (
          <button key={option} type="button" aria-pressed={value === option} onClick={() => onChange(option)}>
            {words}
          </button>
        ))}
      </div>
    </div>
  );
}

/** Refusals that may pass by themselves, so the price can be asked again. */
const PASSING = ["service_down", "offline", "server_error"];

/** The price of what would be made, asked a moment after the person stops changing it. */
function useEstimate(request: JobRequest | null): { estimate: Estimate | null; problem: Problem | null; again: () => void } {
  const { api } = useServices();
  const key = request ? JSON.stringify(request) : null;
  const [answer, setAnswer] = useState<{ key: string; estimate: Estimate | null; problem: Problem | null } | null>(null);
  const [tries, setTries] = useState(0);
  const again = () => {
    setAnswer(null);
    setTries((n) => n + 1);
  };
  useEffect(() => {
    if (!key) return;
    let current = true;
    const wait = setTimeout(
      () =>
        void api.estimate(JSON.parse(key) as JobRequest).then(
          (estimate) => current && setAnswer({ key, estimate, problem: null }),
          (thrown) => current && setAnswer({ key, estimate: null, problem: toProblem(thrown) }),
        ),
      400,
    );
    return () => {
      current = false;
      clearTimeout(wait);
    };
  }, [api, key, tries]);
  // An answer about something else is no answer.
  return answer && answer.key === key ? { ...answer, again } : { estimate: null, problem: null, again };
}

/** The price of what is asked, whether the credits cover it, and the start. */
function useNewJob(request: JobRequest | null, started?: () => void) {
  const { api } = useServices();
  const navigate = useNavigate();
  const credits = useCreditBalance();
  const [starting, setStarting] = useState(false);
  const [refused, setRefused] = useState<Problem | null>(null);
  const { estimate, problem, again } = useEstimate(request);
  const free = credits ? credits.balance - credits.held : null;
  const short = estimate !== null && free !== null && estimate.credits > free;
  const asked = request ? JSON.stringify(request) : null;
  // A refusal was about what was asked then.
  useEffect(() => setRefused(null), [asked]);

  async function make(event: FormEvent) {
    event.preventDefault();
    if (!request || !estimate || short || starting) return;
    setStarting(true);
    setRefused(null);
    try {
      const { jobId } = await api.createJob(request);
      askToNotifyOnce();
      track("job_started", { source: request.source.type, maxClips: request.options.maxClips, credits: estimate.credits });
      creditsChanged();
      started?.();
      navigate(paths.job(jobId));
    } catch (thrown) {
      const refusal = toProblem(thrown);
      // The balance shown was out of date.
      if (refusal.code === "out_of_credits") creditsChanged();
      setRefused(refusal);
      setStarting(false);
    }
  }

  return { request, estimate, problem, again, refused, starting, free, short, selling: !!credits?.packs.length, make };
}

/** What it costs and how long it takes, and what stands in the way. `files`: how many are joined, when more than one. */
function Quote({ job, whole, files }: { job: ReturnType<typeof useNewJob>; whole: boolean; files?: number }) {
  const { request, estimate, problem, again, refused, free, short, selling } = job;
  const shown = refused ?? problem;
  // A link YouTube will not give us, or not yet: more is said of what to do.
  const help = request?.source.type === "youtube" ? linkHelp(shown?.code) : null;
  return (
    <>
      {request ? (
        <div className="price" role="status">
          {estimate ? (
            <>
              {/* "Edit my video" costs what it says; clips are charged by what they cost to make, never more than this. */}
              <strong>{whole ? creditsText(estimate.credits) : `Up to ${creditsText(estimate.credits)}`}</strong>
              <span className="muted">
                {files && estimate.seconds !== undefined ? `${files} files, ${clipLength(estimate.seconds)} in all · ` : ""}
                {whole ? "" : "usually less · "}ready in {takes(estimate.etaSeconds)}
                {free !== null ? ` · you have ${creditsText(free)}` : ""}
              </span>
            </>
          ) : problem ? null : (
            <>
              <Spinner /> <span className="muted">Working out the price…</span>
            </>
          )}
        </div>
      ) : null}
      <FormError problem={shown && help?.fix ? { ...shown, fix: help.fix } : shown} />
      {problem && PASSING.includes(problem.code) ? (
        <div>
          <Button onClick={again}>Try again</Button>
        </div>
      ) : null}
      {short && !refused ? (
        <div className="notice" role="alert">
          <div className="notice-title">Not enough credits</div>
          <div>
            You need {creditsText(estimate!.credits)} for this video and have {creditsText(free!)}. Try {files ? "fewer or shorter files" : "a shorter video"}.
          </div>
          {selling ? <Link to={paths.account}>Get more credits</Link> : null}
        </div>
      ) : null}
    </>
  );
}

const Clips = ({ value, onChange }: { value: number; onChange: (value: number) => void }) => <Segmented label="Clips, at most" value={value} options={MOST_CLIPS.map((n): [number, string] => [n, String(n)])} onChange={onChange} />;

/** A file from the computer or the phone. */
function UploadCard({ kind, setKind, chooser }: { kind: JobKind; setKind: (kind: JobKind) => void; chooser: RefObject<HTMLInputElement | null> }) {
  const { edits } = useServices();
  const { editor, motion, clean, broll } = useUser();
  const { uploads, add, used } = useUploads();
  const [leftOut, setLeftOut] = useState(0);
  const [maxClips, setMaxClips] = useState(10);
  const [autoEdit, setAutoEdit] = useState<AutoEdit>({ strength: "normal", format: "9:16" });
  // Motion graphics are off until the person turns them on (founder, 2027-01-01: the looks wait for reels they pick).
  const [graphics, setGraphics] = useState(false);
  // Stock b-roll costs extra: off until the person turns it on.
  const [footage, setFootage] = useState(false);
  // Where the clean look is offered it is what is chosen to begin with. It has no motion graphics.
  const [simple, setSimple] = useState(true);
  const [over, setOver] = useState(false);

  const offered = !!edits && editor === true;
  /** Several files, which are joined: only for "Edit my video". */
  const many = uploads.length > 1;
  /** The video is edited as a whole: only then can more than one file be chosen or dropped. */
  const whole = offered && (kind === "edit_full" || many);
  const styled = clean === true && simple;
  const graphicsOffered = motion === true && !styled;
  const withBroll = broll === true && footage;
  const added = [graphicsOffered && graphics ? "motion graphics" : "", withBroll ? "b-roll" : ""].filter(Boolean).join(" and ");
  // With the file taken away the box is as it was: it offers to edit the next one.
  const none = uploads.length === 0;
  useEffect(() => {
    if (none) setLeftOut(0);
    if (none || many) setKind("edit_full");
  }, [none, many, setKind]);
  const keys = uploads.flatMap((upload) => upload.key ?? []);
  const uploaded = !none && keys.length === uploads.length;
  const sending = uploads.some((upload) => !upload.key && !upload.problem);
  const stopped = uploads.some((upload) => upload.problem);
  const request: JobRequest | null = uploaded
    ? { source: many ? { type: "upload", keys } : { type: "upload", key: keys[0] }, options: { contentType: "auto", language: "auto", maxClips: whole ? 1 : maxClips }, ...(whole ? { kind: "edit_full" as const, autoEdit: { ...autoEdit, ...(motion ? { motion: graphicsOffered && graphics } : {}), ...(withBroll ? { broll: true } : {}), ...(styled ? { style: "clean" as const } : {}) } } : {}) }
    : null;
  const job = useNewJob(request, used);

  // A file dropped beside the box must not open in place of the page.
  useEffect(() => {
    const keep = (event: globalThis.DragEvent) => event.dataTransfer?.types.includes("Files") && event.preventDefault();
    window.addEventListener("dragover", keep);
    window.addEventListener("drop", keep);
    return () => {
      window.removeEventListener("dragover", keep);
      window.removeEventListener("drop", keep);
    };
  }, []);

  function choose(files: File[]) {
    if (files.length) setLeftOut(add(whole ? files : files.slice(0, 1), whole ? MOST_FILES : 1));
  }

  function drop(event: DragEvent) {
    event.preventDefault();
    setOver(false);
    // With one file that is made into clips, or nothing new to add to, what is dropped is not taken.
    if (none || whole) choose(Array.from(event.dataTransfer.files));
  }

  return (
    <Card>
      <form className="stack" style={{ gap: 16 }} onSubmit={job.make} noValidate>
        <div>
          <h2>Upload a video</h2>
          <p className="muted">
            {many ? "We join your files in this order first. " : ""}
            {whole ? `We cut the filler words and long pauses${added ? ` and add ${added}` : ""}. You get one finished video.` : "We pick the best moments and make short clips from it."}
          </p>
        </div>
        {!none ? (
          <div className="stack" onDragOver={(e) => e.dataTransfer.types.includes("Files") && e.preventDefault()} onDrop={(e) => e.dataTransfer.types.includes("Files") && drop(e)}>
            <UploadPanel />
            {whole && uploads.length < MOST_FILES ? (
              <div>
                <Button onClick={() => chooser.current?.click()}>Add another take</Button>
              </div>
            ) : null}
            {leftOut ? (
              <p className="muted small" role="status">
                Up to {MOST_FILES} files can be joined: {leftOut} {leftOut === 1 ? "was" : "were"} left out.
              </p>
            ) : null}
          </div>
        ) : (
          <div className={`drop big ${over ? "over" : ""}`} onDragOver={(e) => (e.preventDefault(), setOver(true))} onDragLeave={() => setOver(false)} onDrop={drop}>
            <span className="drop-hint">Drop your video here</span>
            <Button variant="primary" large onClick={() => chooser.current?.click()}>
              Choose a video
            </Button>
            {whole ? <span className="muted small">Recorded it in several takes? Choose them all: we join them into one video.</span> : null}
          </div>
        )}
        <input
          ref={chooser}
          type="file"
          accept={VIDEO_ACCEPT}
          multiple={whole}
          aria-label="Video file"
          hidden
          onChange={(event) => {
            const files = Array.from(event.target.files ?? []);
            // The same file can be chosen again.
            event.target.value = "";
            if (files.length) {
              choose(files);
              // (It may have been chosen from further down the page.)
              chooser.current?.closest(".card")?.scrollIntoView?.({ block: "nearest" });
            }
          }}
        />
        {sending ? <p className="muted small">{many ? "Keep this tab open while they upload. The price shows when all are done." : "Keep this tab open while it uploads. The price shows when it is done."}</p> : null}
        {many && stopped ? <p className="muted small">Resume or remove the file that did not upload to see the price.</p> : null}
        {!none && !many && offered ? <Segmented label="What to make" value={kind} options={KINDS} onChange={setKind} /> : null}
        {whole ? (
          <>
            {clean ? <StyleChoice simple={simple} onChange={setSimple} /> : null}
            {graphicsOffered ? <Segmented label="Motion graphics" value={graphics ? "on" : "off"} options={ON_OFF} onChange={(chosen) => setGraphics(chosen === "on")} /> : null}
            {broll === true ? (
              <>
                <Segmented label="B-roll" value={footage ? "on" : "off"} options={ON_OFF} onChange={(chosen) => setFootage(chosen === "on")} />
                <p className="muted small">Short stock videos over the words they show. Costs a little extra; you do not pay for it if none can be added.</p>
              </>
            ) : null}
            <details className="more-choices">
              <summary>More choices</summary>
              <div className="stack">
                <Segmented label="How tight" value={autoEdit.strength} options={STRENGTHS} onChange={(strength) => setAutoEdit({ ...autoEdit, strength })} />
                <Segmented label="Shape" value={autoEdit.format} options={FORMATS} onChange={(format) => setAutoEdit({ ...autoEdit, format })} />
                <p className="muted small">Tall is for Shorts and Reels, wide is for YouTube. A tall video made wide has black at its sides.</p>
              </div>
            </details>
          </>
        ) : !none ? (
          <Clips value={maxClips} onChange={setMaxClips} />
        ) : null}
        <Quote job={job} whole={whole} files={many ? uploads.length : undefined} />
        {/* A recording too long to be edited as a whole can still be made into clips. */}
        {whole && !many && job.problem?.code === "too_long" ? (
          <div>
            <Button onClick={() => setKind("clips")}>Make clips from it instead</Button>
          </div>
        ) : null}
        {!none ? (
          <div>
            <Button variant="primary" large type="submit" busy={job.starting} disabled={!job.estimate || job.short}>
              {whole ? "Edit video" : "Make clips"}
            </Button>
          </div>
        ) : (
          <>
            {offered && job.free !== null && editMinutes(job.free) ? (
              <p className="muted small">
                Your {creditsText(job.free)} are enough for {editMinutes(job.free)}.
              </p>
            ) : null}
            <p className="muted small">
              {whole ? "Up to 15 minutes of recording, and at most 10 minutes once it is cut: a longer video is not made, and you are not charged. 120 credits for each 10 minutes of recording, at least 10. " : ""}You see the price before anything starts.
            </p>
          </>
        )}
      </form>
    </Card>
  );
}

/** A video that is on YouTube already. `onFile`: the person takes up the offer to upload its file instead. */
function LinkCard({ onFile }: { onFile: () => void }) {
  const { uploads } = useUploads();
  const [link, setLink] = useState("");
  const [maxClips, setMaxClips] = useState(10);
  const url = youtubeLink(link);
  const job = useNewJob(url ? { source: { type: "youtube", url }, options: { contentType: "auto", language: "auto", maxClips } } : null);
  const refusal = job.refused ?? job.problem;
  // With no video to be had there is no button to press: only what to do instead.
  const startable = !!url && !(refusal && (linkHelp(refusal.code).fix || refusal.code === "too_long" || refusal.code === "bad_input"));
  return (
    <Card>
      <form className="stack" onSubmit={job.make} noValidate>
        <div>
          <h2>Paste a YouTube link</h2>
          <p className="muted">We pick the best moments and make short clips.</p>
        </div>
        <input className="field auth-field" aria-label="YouTube link" inputMode="url" autoCapitalize="none" spellCheck={false} placeholder="https://www.youtube.com/watch?v=…" value={link} onChange={(e) => setLink(e.target.value)} />
        {link.trim() && !url ? (
          <p className="muted small" role="status">
            {notALink(link)}
          </p>
        ) : null}
        {startable ? <Clips value={maxClips} onChange={setMaxClips} /> : null}
        <Quote job={job} whole={false} />
        {url && linkHelp(refusal?.code).byFile && !uploads.length ? (
          <div>
            <Button variant="primary" onClick={onFile}>
              Upload the video file
            </Button>
          </div>
        ) : null}
        {startable ? (
          <div>
            <Button variant="primary" large type="submit" busy={job.starting} disabled={!job.estimate || job.short}>
              Make clips
            </Button>
          </div>
        ) : link.trim() ? null : (
          <p className="muted small">You see the price before anything starts.</p>
        )}
      </form>
    </Card>
  );
}

export function NewVideo() {
  const credits = useCreditBalance();
  // What an upload is made into, and the file chooser: the link's box offers both when it cannot have a video.
  const [kind, setKind] = useState<JobKind>("edit_full");
  const chooser = useRef<HTMLInputElement>(null);
  return (
    <>
      {credits && credits.balance - credits.held <= 0 ? (
        <div className="notice" role="status">
          You have no credits left, so nothing new can be started. {credits.packs.length ? <Link to={paths.account}>Get more credits</Link> : null}
        </div>
      ) : null}
      <UploadCard kind={kind} setKind={setKind} chooser={chooser} />
      <LinkCard
        onFile={() => {
          // They came for clips, so the file is made into clips too.
          setKind("clips");
          chooser.current?.click();
        }}
      />
    </>
  );
}
