// A video from a typed idea (docs/phase3-faceless.md): the idea and its length, then the script the person reads and may
// change, with the video's price, then the video's own page (JobPage). Only shown while the API offers it.

import { useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import type { FacelessLanguage, FacelessLength, FacelessOptions, Script, ScriptLine } from "../bridge/cloudApi";
import type { Problem } from "../bridge/types";
import { creditsText } from "../lib/credits";
import { toProblem } from "../lib/problem";
import { APP_NAME } from "../lib/steps";
import { Button, Card, ErrorNotice, PageHeader, Spinner } from "../ui";
import { track } from "./analytics";
import { creditsChanged, useCreditBalance } from "./credits";
import { FormError, formProblem, useSubmit } from "./form";
import { Segmented } from "./NewVideo";
import { paths } from "./paths";
import { useServices } from "./services";

const LANGUAGES: [FacelessLanguage, string][] = [["en", "English"], ["hi", "Hindi"], ["hinglish", "Hinglish"]];
const LEAST_LINES = 3;
const MOST_IDEA = 300;
const MOST_TEXT = 200;
const MOST_PICTURE = 400;

/** The lengths on offer and their prices. */
function useOptions(): { options: FacelessOptions | null; problem: Problem | null } {
  const { api } = useServices();
  const [answer, setAnswer] = useState<{ options: FacelessOptions | null; problem: Problem | null }>({ options: null, problem: null });
  useEffect(() => {
    let gone = false;
    void api.facelessOptions().then(
      (options) => !gone && setAnswer({ options, problem: null }),
      (thrown) => !gone && setAnswer({ options: null, problem: toProblem(thrown) }),
    );
    return () => void (gone = true);
  }, [api]);
  return answer;
}

/** What can be spent now; null until it is known. */
function useFree(): number | null {
  const balance = useCreditBalance();
  return balance ? balance.balance - balance.held : null;
}

const Short = ({ need, free }: { need: number; free: number }) => (
  <div className="notice" role="alert">
    <div className="notice-title">Not enough credits</div>
    <div>
      You need {creditsText(need)} and have {creditsText(free)}.
    </div>
  </div>
);

export function IdeaPage() {
  const { api } = useServices();
  const navigate = useNavigate();
  const { options, problem } = useOptions();
  const free = useFree();
  const [idea, setIdea] = useState("");
  const [language, setLanguage] = useState<FacelessLanguage>("en");
  const [seconds, setSeconds] = useState(60);
  const length = options?.lengths.find((one) => one.seconds === seconds) ?? options?.lengths.at(-1);
  const short = !!options && free !== null && options.scriptCredits > free;
  const write = useSubmit(async () => {
    const { jobId } = await api.writeScript({ idea: idea.trim(), language, seconds: length!.seconds });
    creditsChanged();
    navigate(paths.script(jobId));
  });

  return (
    <div className="page">
      <PageHeader title="Idea to video">Type one line. {APP_NAME} writes a script, reads it aloud, draws the pictures and adds captions. No camera needed.</PageHeader>
      <Card>
        <form
          className="stack"
          style={{ gap: 16 }}
          noValidate
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            if (length && idea.trim().length >= 3 && !short) void write.submit();
          }}
        >
          <label className="labelled">
            <span>Your idea</span>
            <textarea className="field" rows={3} maxLength={MOST_IDEA} placeholder="A short story about Hanuman and the sun" value={idea} onChange={(event) => setIdea(event.target.value)} />
          </label>
          <Segmented label="Language" value={language} options={LANGUAGES} onChange={setLanguage} />
          {options && length ? (
            <>
              <Segmented label="Length" value={length.seconds} options={options.lengths.map((one): [number, string] => [one.seconds, `${one.seconds} sec`])} onChange={setSeconds} />
              <div className="price" role="status">
                <strong>Script: up to {creditsText(options.scriptCredits)}</strong>
                <span className="muted">
                  then the video: up to {creditsText(length.credits)}, usually less
                  {free !== null ? ` · you have ${creditsText(free)}` : ""}
                </span>
              </div>
              <p className="muted small">You pay what it costs to make, never more than shown. You read the script before any video is made.</p>
            </>
          ) : problem ? null : (
            <Spinner />
          )}
          <FormError problem={write.problem ?? problem} />
          {short ? <Short need={options!.scriptCredits} free={free!} /> : null}
          {!short && length && free !== null && free - options!.scriptCredits < length.credits ? (
            <p className="notice" role="status">
              Your credits pay for the script, but may not be enough for the video afterwards.
            </p>
          ) : null}
          <p className="muted small">No real people, brands or addresses. Every video is marked “Made with AI”, and you answer for what you post.</p>
          <div>
            <Button variant="primary" large type="submit" busy={write.busy} disabled={!length || idea.trim().length < 3 || short}>
              Write the script
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}

/** The script job, asked about until it has ended. */
function useScript(jobId: string) {
  const { api, pollMs } = useServices();
  const [script, setScript] = useState<Script | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout>;
    const poll = () =>
      void api.script(jobId).then(
        (next) => {
          if (gone) return;
          setScript(next);
          setProblem(null);
          if (next.status === "working") timer = setTimeout(poll, pollMs);
          else creditsChanged();
        },
        (thrown) => {
          if (gone) return;
          const found = toProblem(thrown);
          setProblem(found);
          // A dropped connection or a server's bad moment passes by itself.
          if (found.code === "offline" || found.code === "server_error") timer = setTimeout(poll, pollMs);
        },
      );
    poll();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [api, jobId, pollMs]);
  return { script, problem };
}

const words = (value: string) => value.split(/\s+/).filter(Boolean).length;
const letters = (value: string) => [...value].length;

function Editor({ jobId, title, draft, length }: { jobId: string; title: string; draft: ScriptLine[]; length: FacelessLength }) {
  const { api } = useServices();
  const navigate = useNavigate();
  const free = useFree();
  // A key of its own for each line, so that removing one does not move the others' words.
  const [lines, setLines] = useState(() => draft.map((line, key) => ({ key, text: line.text, picture: line.picture ?? "" })));

  // What the voice reads for a line left as it was written; a changed line is read as it now stands.
  const said = new Map(draft.map((line) => [line.text, line.say]));
  const tidy = (value: string) => value.replace(/\s+/g, " ").trim();
  const voice = (text: string) => said.get(tidy(text));
  const total = lines.reduce((sum, line) => sum + Math.max(words(tidy(line.text)), words(voice(line.text) ?? "")), 0);
  const characters = lines.reduce((sum, line) => sum + Math.max(letters(tidy(line.text)), letters(voice(line.text) ?? "")), 0);
  const wrong = lines.some((line) => !tidy(line.text))
    ? "Every line needs words."
    : total > length.maxWords || characters > length.maxChars
      ? `Too long for ${length.seconds} seconds: shorten or remove a line.`
      : null;
  const short = free !== null && length.credits > free;

  const change = (key: number, more: { text?: string; picture?: string }) => setLines((now) => now.map((line) => (line.key === key ? { ...line, ...more } : line)));
  const make = useSubmit(async () => {
    const approved = lines.map(({ text, picture }) => ({ text: tidy(text), ...(tidy(picture) ? { picture: tidy(picture) } : {}) }));
    const { jobId: video } = await api.makeVideo(jobId, approved);
    track("job_started", { source: "idea", seconds: length.seconds, credits: length.credits });
    creditsChanged();
    navigate(paths.job(video));
  });

  return (
    <form
      className="stack"
      style={{ gap: 16 }}
      noValidate
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (!wrong && !short) void make.submit();
      }}
    >
      <PageHeader title={title}>Read the script and change what you like. Each line is said aloud, shown as a caption and gets a picture.</PageHeader>
      <Card>
        <div className="stack" style={{ gap: 14 }}>
          <ol className="script-lines" aria-label="Script">
            {lines.map((line, at) => (
              <li key={line.key} className="script-line">
                <label className="labelled">
                  <span>Line {at + 1}</span>
                  <textarea className="field" rows={2} maxLength={MOST_TEXT} value={line.text} onChange={(event) => change(line.key, { text: event.target.value })} />
                </label>
                {voice(line.text) && voice(line.text) !== tidy(line.text) ? <p className="muted small">The voice reads: {voice(line.text)}</p> : null}
                <label className="labelled">
                  <span>Picture for line {at + 1}</span>
                  <textarea className="field" rows={2} maxLength={MOST_PICTURE} placeholder="Leave empty to draw it from the line" value={line.picture} onChange={(event) => change(line.key, { picture: event.target.value })} />
                </label>
                <div>
                  <Button disabled={lines.length <= LEAST_LINES} aria-label={`Remove line ${at + 1}`} onClick={() => setLines((now) => now.filter((other) => other.key !== line.key))}>
                    Remove
                  </Button>
                </div>
              </li>
            ))}
          </ol>
          <div className="row spread">
            <Button disabled={lines.length >= length.maxLines} onClick={() => setLines((now) => [...now, { key: Math.max(0, ...now.map((line) => line.key)) + 1, text: "", picture: "" }])}>
              Add a line
            </Button>
            <span className="muted small">
              {total} of {length.maxWords} words · {characters} of {length.maxChars} characters
            </span>
          </div>
        </div>
      </Card>
      <Card>
        <div className="stack">
          <div className="price" role="status">
            <strong>This video: up to {creditsText(length.credits)}</strong>
            <span className="muted">
              {length.seconds} seconds · usually less{free !== null ? ` · you have ${creditsText(free)}` : ""}
            </span>
          </div>
          <p className="muted small">The video is marked “Made with AI”. You answer for what you post.</p>
          {wrong ? (
            <p className="notice" role="alert">
              {wrong}
            </p>
          ) : null}
          <FormError problem={make.problem} />
          {short ? <Short need={length.credits} free={free!} /> : null}
          <div>
            <Button variant="primary" large type="submit" busy={make.busy} disabled={!!wrong || short}>
              Make the video
            </Button>
          </div>
        </div>
      </Card>
    </form>
  );
}

function ScriptView({ jobId }: { jobId: string }) {
  const { api } = useServices();
  const navigate = useNavigate();
  const { options, problem: noOptions } = useOptions();
  const { script, problem } = useScript(jobId);
  const cancel = useSubmit(async () => {
    await api.cancelJob(jobId);
    creditsChanged();
    navigate(paths.faceless);
  });
  const length = options?.lengths.find((one) => one.seconds === script?.seconds);
  const back = <Link to={paths.faceless}>Try another idea</Link>;

  if (script?.status === "ready") {
    if (length && script.title) {
      return (
        <div className="page">
          <Editor jobId={jobId} title={script.title} draft={script.lines} length={length} />
        </div>
      );
    }
    // Written, and only the price is still to come, or never will: nothing is being written any more.
    return (
      <div className="page">
        <PageHeader title="Your script" />
        {options || noOptions ? (
          <>
            <FormError problem={noOptions ?? formProblem("This script cannot be made into a video any more.")} />
            {back}
          </>
        ) : (
          <Spinner />
        )}
      </div>
    );
  }
  return (
    <div className="page">
      <PageHeader title="Your script" />
      {script?.status === "failed" ? (
        <>
          <ErrorNotice problem={{ code: script.error?.code ?? "job_failed", message: script.error?.message ?? "The script could not be written.", fix: script.error?.fix ?? "Try another idea.", subject: null, detail: null }} />
          {back}
        </>
      ) : problem || noOptions ? (
        <>
          <FormError problem={problem ?? noOptions} />
          {back}
        </>
      ) : (
        <Card>
          <div className="stack">
            <div className="row">
              <Spinner />
              <h2 aria-live="polite">Writing your script</h2>
            </div>
            <p className="muted small">This takes under a minute.</p>
            <FormError problem={cancel.problem} />
            <div>
              <Button busy={cancel.busy} onClick={() => void cancel.submit()}>
                Cancel
              </Button>
            </div>
          </div>
        </Card>
      )}
    </div>
  );
}

export function ScriptPage() {
  const { id = "" } = useParams();
  // Another script is another page, with nothing kept from this one.
  return <ScriptView key={id} jobId={id} />;
}
