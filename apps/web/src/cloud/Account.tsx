import { useLayoutEffect, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { forgetUploads } from "../bridge/cloudUpload";
import { creditsText } from "../lib/credits";
import { Button, Card, PageHeader, Setting, Switch } from "../ui";
import { Dialog } from "../ui/Dialog";
import { resetAnalytics } from "./analytics";
import { BuyCredits } from "./BuyCredits";
import { editMinutes, useCreditBalance } from "./credits";
import { Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { Connections } from "./posting/Connections";
import { cleanedReturn } from "./returnAddress";
import { saveJson } from "./saveJson";
import { useServices } from "./services";
import { useSession, useUser } from "./session";
import { useSignOut } from "./useSignOut";

export function Account() {
  const { api } = useServices();
  const { end, refresh } = useSession();
  const user = useUser();
  const navigate = useNavigate();
  const credits = useCreditBalance();
  const signOut = useSignOut();
  // The same as main.tsx does on loading, for an arrival inside the app.
  const [query, setQuery] = useSearchParams();
  useLayoutEffect(() => {
    const asked = query.toString();
    const cleaned = cleanedReturn(asked && `?${asked}`);
    if (cleaned !== null) setQuery(cleaned, { replace: true });
  }, [query, setQuery]);
  const [asking, setAsking] = useState(false);
  const [typed, setTyped] = useState("");
  const remove = useSubmit(async () => {
    if (!typed) throw formProblem("Type your password.");
    await api.deleteAccount(typed);
    forgetUploads();
    resetAnalytics();
    end("Your account and your videos were deleted.");
    navigate(paths.signin, { replace: true });
  });

  // Shown as pressed at once; the API's word takes its place.
  const [pressed, setPressed] = useState<boolean | null>(null);
  const emails = pressed ?? user.emailReady === true;
  const setEmails = useSubmit(async () => {
    try {
      await api.setEmailReady(!emails);
      setPressed(!emails);
      await refresh();
    } finally {
      setPressed(null);
    }
  });

  const download = useSubmit(async () => saveJson("clipkit-data.json", await api.exportData()));

  // Nothing typed stays behind for the next person at the screen.
  const close = () => {
    setTyped("");
    remove.setProblem(null);
    setAsking(false);
  };

  return (
    <div className="page">
      <PageHeader title="Account">{user.email}</PageHeader>
      <Card>
        <h2 className="card-title">Credits</h2>
        <p className="account-credits">{credits ? creditsText(credits.balance - credits.held) : "…"}</p>
        {user.editor && credits && editMinutes(credits.balance - credits.held) ? <p className="muted small">Enough for {editMinutes(credits.balance - credits.held)}.</p> : null}
        {credits && credits.held > 0 ? <p className="muted small">{creditsText(credits.held)} set aside for videos being made.</p> : null}
        {credits ? <BuyCredits credits={credits} /> : null}
      </Card>
      {user.posting ? <Connections open={user.posting.length > 0} /> : null}
      <Card>
        {user.emailReady === undefined ? null : (
          <Setting title="Email me when a video is ready" help="Only when it took a while and you were not on its page.">
            <Switch label="Email me when a video is ready" checked={emails} disabled={setEmails.busy} onChange={() => void setEmails.submit()} />
          </Setting>
        )}
        <Setting title="Password" help="We email you a link to choose a new one.">
          <Link className="btn" to={paths.forgot}>
            Change password
          </Link>
        </Setting>
        <Setting title="Sign out" help="On this browser.">
          <Button busy={signOut.busy} onClick={() => void signOut.submit()}>
            Sign out
          </Button>
        </Setting>
        <Setting title="Your data" help="A JSON file with your account details, videos, credits and the list of your files.">
          <Button busy={download.busy} onClick={() => void download.submit()}>
            Download my data
          </Button>
        </Setting>
        <Setting title="Delete account" help="Your videos, clips and remaining credits go with it.">
          <Button variant="danger" onClick={() => setAsking(true)}>
            Delete account…
          </Button>
        </Setting>
        <FormError problem={setEmails.problem ?? signOut.problem ?? download.problem} />
      </Card>
      {asking ? (
        <Dialog title="Delete your account?" onClose={close}>
          <p>This deletes {user.email}, every video and clip in it, and any credits left. It cannot be undone.</p>
          <form className="stack" onSubmit={remove.submit} noValidate>
            <FormError problem={remove.problem} />
            <Field label="Your password" type="password" autoComplete="current-password" value={typed} onChange={(e) => setTyped(e.target.value)} />
            <div className="dialog-actions">
              <Button onClick={close}>Keep my account</Button>
              <Button variant="danger" type="submit" busy={remove.busy}>
                Delete my account
              </Button>
            </div>
          </form>
        </Dialog>
      ) : null}
    </div>
  );
}
