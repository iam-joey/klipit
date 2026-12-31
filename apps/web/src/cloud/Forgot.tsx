import { useState } from "react";
import { Link, useLocation } from "react-router-dom";
import { Button } from "../ui";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";
import { Turnstile } from "./Turnstile";

export function Forgot() {
  const { api, turnstileSiteKey } = useServices();
  const [turnstile, setTurnstile] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [typed, setEmail] = useState<string | null>(null);
  const [sentTo, setSentTo] = useState<string | null>(null);
  // Signed in, this is "Change password" from the account page.
  const { state } = useSession();
  const back = state.kind === "in" ? <Link to={paths.account}>Back to your account</Link> : <Link to={paths.signin}>Back to sign in</Link>;
  const passed = (useLocation().state as { email?: string } | null)?.email;
  const email = typed ?? passed ?? (state.kind === "in" ? state.user.email : "");
  const form = useSubmit(async () => {
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) throw formProblem("Enter your email address, like name@example.com.");
    if (!turnstile) throw formProblem("Wait for the bot check to finish, then try again.");
    try {
      await api.forgot(email.trim(), turnstile);
    } finally {
      setAttempt((n) => n + 1);
    }
    setSentTo(email.trim());
  });

  return (
    <AuthCard title="Forgot your password?" foot={back}>
      {sentTo ? (
        <p role="status">
          If there is an account for <strong>{sentTo}</strong>, we sent it a link to choose a new password.
        </p>
      ) : (
        <form className="stack" onSubmit={form.submit} noValidate>
          <FormError problem={form.problem} />
          <Field label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" autoCapitalize="none" spellCheck={false} autoFocus />
          <Turnstile siteKey={turnstileSiteKey} attempt={attempt} onToken={setTurnstile} onBlocked={() => form.setProblem(formProblem("The bot check could not load. Turn off content blockers for this page and reload."))} />
          <Button variant="primary" large type="submit" busy={form.busy}>
            Send the link
          </Button>
        </form>
      )}
    </AuthCard>
  );
}
