import { useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { MIN_PASSWORD, validate } from "../lib/auth";
import { Button } from "../ui";
import { track } from "./analytics";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { Turnstile } from "./Turnstile";

export function SignUp() {
  const { api, turnstileSiteKey } = useServices();
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const [invite, setInvite] = useState(search.get("invite") ?? "");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [turnstile, setTurnstile] = useState("");
  const [attempt, setAttempt] = useState(0);
  const form = useSubmit(async () => {
    const trouble = validate("signup", email, password) ?? (invite.trim() ? null : "Enter your invite code.");
    if (trouble) throw formProblem(trouble);
    if (!turnstile) throw formProblem("Wait for the bot check to finish, then try again.");
    try {
      await api.signup({ email: email.trim(), password, invite: invite.trim(), turnstile });
    } catch (thrown) {
      // The token is used up, whatever was wrong.
      setAttempt((n) => n + 1);
      throw thrown;
    }
    track("signed_up");
    navigate(paths.checkEmail, { state: { email: email.trim() } });
  });

  return (
    <AuthCard
      title="Create your account"
      lead="Clipkit is invite-only for now."
      foot={
        <>
          Already have an account? <Link to={paths.signin}>Sign in</Link>
        </>
      }
    >
      <form className="stack" onSubmit={form.submit} noValidate>
        <FormError problem={form.problem} />
        <Field label="Invite code" value={invite} onChange={(e) => setInvite(e.target.value)} autoComplete="off" autoCapitalize="none" spellCheck={false} />
        <Field label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" autoCapitalize="none" spellCheck={false} />
        <Field label="Password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" help={`At least ${MIN_PASSWORD} characters.`} />
        <Turnstile siteKey={turnstileSiteKey} attempt={attempt} onToken={setTurnstile} onBlocked={() => form.setProblem(formProblem("The bot check could not load. Turn off content blockers for this page and reload."))} />
        <Button variant="primary" large type="submit" busy={form.busy}>
          Create account
        </Button>
        {/* A new tab: what has been typed stays. */}
        <p className="muted small">
          By signing up you agree to the{" "}
          <Link to={paths.terms} target="_blank" rel="noopener">
            Terms of Service
          </Link>{" "}
          and confirm that you have read the{" "}
          <Link to={paths.privacy} target="_blank" rel="noopener">
            Privacy Policy
          </Link>
          .
        </p>
      </form>
    </AuthCard>
  );
}
