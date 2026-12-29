// The parts that only the web app has: the token screen, the uploads and downloads, the folder question.

import { useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { fileUrl } from "../lib/platform";
import { usePathQuestion } from "../lib/askPath";
import { isDenied, setToken, subscribeDenied } from "../lib/token";
import { useUpload } from "../lib/upload";
import { Dialog } from "./Dialog";
import { Button, ErrorNotice, ProgressBar } from "./index";

/** "Paste your Clipkit token": shown when the server answered 401. The server sets its cookie when the page is opened with `/?token=…`, so that is where this goes. */
export function TokenScreen() {
  const [value, setValue] = useState("");
  // The server sends a token it refused back here with this mark.
  const refused = new URLSearchParams(window.location.search).has("wrong_token");
  const submit = () => {
    const token = value.trim();
    if (!token) return;
    setToken(token);
    // The page that was asked for comes back, now with the cookie (a link to a video or a clip survives the token screen).
    window.location.assign(`${window.location.pathname}?token=${encodeURIComponent(token)}`);
  };
  return (
    <div className="page" style={{ maxWidth: 480, margin: "80px auto" }}>
      <h2>Paste your Clipkit token</h2>
      <p className="muted">This Clipkit server asks for a token before it lets you in. It was printed when the server started.</p>
      {refused ? <div className="notice error" role="alert">That token is not the right one. Check it and try again.</div> : null}
      <form className="row" onSubmit={(event) => (event.preventDefault(), submit())}>
        <input className="field grow" type="password" aria-label="Clipkit token" autoFocus autoComplete="off" value={value} onChange={(event) => setValue(event.target.value)} />
        <Button variant="primary" type="submit" disabled={!value.trim()}>
          Open Clipkit
        </Button>
      </form>
    </div>
  );
}

/** Shows the token screen instead of the app once any request has been refused. */
export function TokenGate({ children }: { children: ReactNode }) {
  const denied = useSyncExternalStore(subscribeDenied, isDenied);
  return denied ? <TokenScreen /> : <>{children}</>;
}

/** The folder question of the web app, where a native chooser would be: the folder is on the server, so its path is typed. Mount it once. */
export function PathDialog() {
  const question = usePathQuestion();
  const [value, setValue] = useState("");
  useEffect(() => setValue(question?.start ?? ""), [question]);
  if (!question) return null;
  return (
    <Dialog title="Folder on the server" onClose={() => question.answer(null)}>
      <p className="muted">Clipkit is running on a server, so type the folder’s path on that machine (for example /data/music). It has to exist already.</p>
      <form className="row" onSubmit={(event) => (event.preventDefault(), value.trim() && question.answer(value.trim()))}>
        <input className="field grow" aria-label="Folder path" autoFocus value={value} onChange={(event) => setValue(event.target.value)} />
        <Button variant="primary" type="submit" disabled={!value.trim()}>
          Use this folder
        </Button>
        <Button variant="plain" onClick={() => question.answer(null)}>
          Cancel
        </Button>
      </form>
    </Dialog>
  );
}

/** The bar and the message of a file going up to the server. */
export function UploadProgress() {
  const upload = useUpload();
  if (!upload) return null;
  if (upload.problem) return <ErrorNotice problem={upload.problem} />;
  return (
    <div role="status">
      <div className="muted small">Uploading {upload.name}… {Math.round(upload.fraction * 100)}%</div>
      <ProgressBar value={upload.fraction * 100} label={`Uploading ${upload.name}`} />
    </div>
  );
}

/** A download link for a file the server made (`/api/file?path=…&download=1`): the files stay on the server and the browser saves them. */
export function DownloadLink({ path, label }: { path: string; label?: string }) {
  return (
    <a className="btn" href={fileUrl(path, true)} download>
      {label ?? "Download"}
    </a>
  );
}
