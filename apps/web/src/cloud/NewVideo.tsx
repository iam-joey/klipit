// The top of Home: a link or a file, what it will cost, and the button.

import { useEffect, useRef, useState, type DragEvent, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import type { Estimate, JobRequest, JobSource } from "../bridge/cloudApi";
import { VIDEO_ACCEPT } from "../bridge/cloudUpload";
import type { Problem } from "../bridge/types";
import { creditsText } from "../lib/credits";
import { toProblem } from "../lib/problem";
import { Button, Card, Spinner } from "../ui";
import { track } from "./analytics";
import { creditsChanged, useCreditBalance } from "./credits";
import { FormError } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { UploadPanel } from "./UploadPanel";
import { useUploads } from "./uploads";
import { takes, youtubeLink } from "./words";

const MOST_CLIPS = [5, 10, 20, 30];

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

export function NewVideo() {
  const { api } = useServices();
  const navigate = useNavigate();
  const { upload, start, used } = useUploads();
  const balance = useCreditBalance();
  const [link, setLink] = useState("");
  const [maxClips, setMaxClips] = useState(10);
  const [over, setOver] = useState(false);
  const [starting, setStarting] = useState(false);
  const [refused, setRefused] = useState<Problem | null>(null);
  const chooser = useRef<HTMLInputElement>(null);

  const url = youtubeLink(link);
  // A chosen file is what gets made, until it is removed.
  const uploaded: JobSource | null = upload?.key ? { type: "upload", key: upload.key } : null;
  const source: JobSource | null = upload ? uploaded : url ? { type: "youtube", url } : null;
  const request: JobRequest | null = source ? { source, options: { contentType: "auto", language: "auto", maxClips } } : null;
  const { estimate, problem, again } = useEstimate(request);
  const free = balance ? balance.balance - balance.held : null;
  const short = estimate !== null && free !== null && estimate.credits > free;
  useEffect(() => setRefused(null), [link, upload?.key, maxClips]);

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

  function drop(event: DragEvent) {
    event.preventDefault();
    setOver(false);
    const file = event.dataTransfer.files[0];
    if (file) start(file);
  }

  async function make(event: FormEvent) {
    event.preventDefault();
    if (!request || !estimate || short || starting) return;
    setStarting(true);
    setRefused(null);
    try {
      const { jobId } = await api.createJob(request);
      track("job_started", { source: request.source.type, maxClips: request.options.maxClips, credits: estimate.credits });
      creditsChanged();
      used();
      navigate(paths.job(jobId));
    } catch (thrown) {
      const refusal = toProblem(thrown);
      // The balance shown was out of date.
      if (refusal.code === "out_of_credits") creditsChanged();
      setRefused(refusal);
      setStarting(false);
    }
  }

  return (
    <Card>
      <form className="stack" style={{ gap: 16 }} onSubmit={make} noValidate>
        {upload ? null : (
          <label className="labelled">
            <span>YouTube link</span>
            <input className="field auth-field" inputMode="url" autoCapitalize="none" spellCheck={false} placeholder="https://www.youtube.com/watch?v=…" value={link} onChange={(e) => setLink(e.target.value)} />
          </label>
        )}
        {link.trim() && !url && !upload ? <p className="muted small">That is not a link to a YouTube video. Paste a watch, youtu.be or Shorts link.</p> : null}
        {upload ? (
          <UploadPanel />
        ) : (
          <div className={`drop ${over ? "over" : ""}`} onDragOver={(e) => (e.preventDefault(), setOver(true))} onDragLeave={() => setOver(false)} onDrop={drop}>
            <span>Or drop a video file here</span>
            <Button onClick={() => chooser.current?.click()}>Choose a file…</Button>
          </div>
        )}
        <input
          ref={chooser}
          type="file"
          accept={VIDEO_ACCEPT}
          aria-label="Video file"
          hidden
          onChange={(event) => {
            const file = event.target.files?.[0];
            // The same file can be chosen again.
            event.target.value = "";
            if (file) start(file);
          }}
        />
        <div className="labelled">
          <span>Clips, at most</span>
          <div className="segmented" role="group" aria-label="Clips, at most">
            {MOST_CLIPS.map((n) => (
              <button key={n} type="button" aria-pressed={maxClips === n} onClick={() => setMaxClips(n)}>
                {n}
              </button>
            ))}
          </div>
        </div>
        {request ? (
          <div className="price" role="status">
            {estimate ? (
              <>
                <strong>{creditsText(estimate.credits)}</strong>
                <span className="muted">
                  ready in {takes(estimate.etaSeconds)}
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
        <FormError problem={refused ?? problem} />
        {problem && PASSING.includes(problem.code) ? (
          <div>
            <Button onClick={again}>Try again</Button>
          </div>
        ) : null}
        {short && !refused ? (
          <div className="notice" role="alert">
            <div className="notice-title">Not enough credits</div>
            <div>
              You need {creditsText(estimate!.credits)} for this video and have {creditsText(free!)}. Try a shorter video.
            </div>
          </div>
        ) : null}
        <div>
          <Button variant="primary" large type="submit" busy={starting} disabled={!estimate || short}>
            Make clips
          </Button>
        </div>
      </form>
    </Card>
  );
}
