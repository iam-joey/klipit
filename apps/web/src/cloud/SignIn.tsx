import { useState } from "react";
import { Link } from "react-router-dom";
import { validate } from "../lib/auth";
import { Button } from "../ui";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";

/** Once signed in, the router takes the person on (CloudApp's `SignedOutOnly`). */
export function SignIn() {
  const { api } = useServices();
  const { refresh, state } = useSession();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const form = useSubmit(async () => {
    const trouble = validate("signin", email, password);
    if (trouble) throw formProblem(trouble);
    await api.signin(email.trim(), password);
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
        <Field label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" autoCapitalize="none" spellCheck={false} autoFocus />
        <Field label="Password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" />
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
