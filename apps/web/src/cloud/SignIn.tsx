import { useState } from "react";
import { Link } from "react-router-dom";
import { CloudError } from "../bridge/cloudApi";
import { validate } from "../lib/auth";
import { Button } from "../ui";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";
import { Turnstile } from "./Turnstile";

/** Once signed in, the router takes the person on (CloudApp's `SignedOutOnly`). */
export function SignIn() {
  const { api, turnstileSiteKey } = useServices();
  const { refresh, state } = useSession();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  // The bot check joins the form after three failed tries, or as soon as the API asks for it.
  const [failed, setFailed] = useState(0);
  const checked = failed >= 3;
  const [turnstile, setTurnstile] = useState("");
  const [attempt, setAttempt] = useState(0);
  const form = useSubmit(async () => {
    const trouble = validate("signin", email, password);
    if (trouble) throw formProblem(trouble);
    if (checked && !turnstile) throw formProblem("Wait for the bot check to finish, then try again.");
    try {
      await api.signin(email.trim(), password, checked ? turnstile : undefined);
    } catch (thrown) {
      if (thrown instanceof CloudError) {
        if (thrown.code === "not_signed_in") setFailed((n) => n + 1);
        if (thrown.code === "turnstile_failed") setFailed(3);
      }
      // A token works once.
      setAttempt((n) => n + 1);
      throw thrown;
    }
    if (!(await refresh())) throw formProblem("Signed in, but your account could not be loaded. Allow cookies for this site and try again.");
  });
  const notice = state.kind === "out" ? state.notice : null;

  return (
    <AuthCard
      title="Sign in"
      foot={
        <>
          New here? <Link to={paths.signup}>Create an account</Link>
        </>
      }
    >
      {notice ? (
        <div className="notice good" role="status">
          {notice}
        </div>
      ) : null}
      <form className="stack" onSubmit={form.submit} noValidate>
        <FormError problem={form.problem} />
        {/* The API answers an unconfirmed address like a wrong password, so both are told what to do about it. */}
        {form.problem?.code === "not_signed_in" ? (
          <p className="small">
            New here and haven't confirmed your email yet? Or forgot your password?{" "}
            <Link to={paths.forgot} state={{ email: email.trim() }}>
              Get a new link
            </Link>
            : setting a password with it also confirms your email.
          </p>
        ) : null}
        <Field label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" autoCapitalize="none" spellCheck={false} autoFocus />
        <Field label="Password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" />
        {checked ? <Turnstile siteKey={turnstileSiteKey} attempt={attempt} onToken={setTurnstile} onBlocked={() => form.setProblem(formProblem("The bot check could not load. Turn off content blockers for this page and reload."))} /> : null}
        <Button variant="primary" large type="submit" busy={form.busy}>
          Sign in
        </Button>
        <p className="small">
          <Link to={paths.forgot}>Forgot your password?</Link>
        </p>
      </form>
    </AuthCard>
  );
}
