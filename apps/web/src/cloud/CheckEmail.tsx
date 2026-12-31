import { useEffect } from "react";
import { Link, useLocation } from "react-router-dom";
import { Button } from "../ui";
import { AuthCard, FormError } from "./form";
import { paths } from "./paths";
import { useSession, useUser } from "./session";
import { useSignOut } from "./useSignOut";

const SPAM = "Nothing after a few minutes? Look in the spam folder.";

/** After the sign-up form, where the API signs nobody in until the email is confirmed. */
export function CheckEmail() {
  const email = (useLocation().state as { email?: string } | null)?.email;
  return (
    <AuthCard title="Check your email" foot={<Link to={paths.signin}>Back to sign in</Link>}>
      <p>
        We sent a link to {email ? <strong>{email}</strong> : "your email address"}. Press it to finish making your account.
      </p>
      <p className="muted small">
        {SPAM} Or <Link to={paths.signup}>sign up again</Link> with the right address.
      </p>
    </AuthCard>
  );
}

/** Signed in, but the email is not confirmed: nothing else opens until it is. */
export function ConfirmEmail() {
  const { email } = useUser();
  const { refresh } = useSession();
  const signOut = useSignOut();

  // The link is usually pressed in another tab: coming back here looks again.
  useEffect(() => {
    const back = () => document.visibilityState === "visible" && void refresh();
    document.addEventListener("visibilitychange", back);
    window.addEventListener("focus", back);
    return () => {
      document.removeEventListener("visibilitychange", back);
      window.removeEventListener("focus", back);
    };
  }, [refresh]);

  return (
    <AuthCard
      title="Check your email"
      foot={
        <button type="button" className="link" onClick={() => void signOut.submit()}>
          Sign out
        </button>
      }
    >
      <p>
        We sent a link to <strong>{email}</strong>. Press it to finish making your account.
      </p>
      <p className="muted small">{SPAM} Signing out and in again sends a new link.</p>
      <FormError problem={signOut.problem} />
      <Button variant="primary" large onClick={() => void refresh()}>
        I pressed the link
      </Button>
    </AuthCard>
  );
}
