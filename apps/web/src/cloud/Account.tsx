import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { creditsText } from "../lib/credits";
import { Button, Card, PageHeader, Setting } from "../ui";
import { Dialog } from "../ui/Dialog";
import { useCreditBalance } from "./credits";
import { FormError, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession, useUser } from "./session";
import { useSignOut } from "./useSignOut";

export function Account() {
  const { api } = useServices();
  const { end } = useSession();
  const user = useUser();
  const navigate = useNavigate();
  const credits = useCreditBalance();
  const signOut = useSignOut();
  const [asking, setAsking] = useState(false);
  const [linkSent, setLinkSent] = useState(false);
  const password = useSubmit(async () => {
    await api.forgot(user.email);
    setLinkSent(true);
  });
  const remove = useSubmit(async () => {
    await api.deleteAccount();
    end("Your account and your videos were deleted.");
    navigate(paths.signin, { replace: true });
  });

  return (
    <div className="page">
      <PageHeader title="Account">{user.email}</PageHeader>
      <Card>
        <h3>Credits</h3>
        <p className="account-credits">{credits ? creditsText(credits.balance) : "…"}</p>
        {credits && credits.held > 0 ? <p className="muted small">{creditsText(credits.held)} set aside for videos being made.</p> : null}
      </Card>
      <Card>
        <Setting title="Password" help={linkSent ? `We sent a link to ${user.email}.` : "We email you a link to choose a new one."}>
          <Button busy={password.busy} disabled={linkSent} onClick={() => void password.submit()}>
            Change password
          </Button>
        </Setting>
        <Setting title="Sign out" help="On this browser.">
          <Button busy={signOut.busy} onClick={() => void signOut.submit()}>
            Sign out
          </Button>
        </Setting>
        <Setting title="Delete account" help="Your videos, clips and remaining credits go with it.">
          <Button variant="danger" onClick={() => setAsking(true)}>
            Delete account…
          </Button>
        </Setting>
        <FormError problem={password.problem ?? signOut.problem} />
      </Card>
      {asking ? (
        <Dialog
          title="Delete your account?"
          onClose={() => {
            remove.setProblem(null);
            setAsking(false);
          }}
        >
          <p>This deletes {user.email}, every video and clip in it, and any credits left. It cannot be undone.</p>
          <FormError problem={remove.problem} />
          <div className="dialog-actions">
            <Button onClick={() => setAsking(false)}>Keep my account</Button>
            <Button variant="danger" busy={remove.busy} onClick={() => void remove.submit()}>
              Delete my account
            </Button>
          </div>
        </Dialog>
      ) : null}
    </div>
  );
}
