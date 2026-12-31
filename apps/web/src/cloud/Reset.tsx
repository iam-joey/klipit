import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { MIN_PASSWORD } from "../lib/auth";
import { Button } from "../ui";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";
import { useLinkToken } from "./useLinkToken";

/** The page an email's "new password" link opens. */
export function Reset() {
  const { api } = useServices();
  const { end } = useSession();
  const navigate = useNavigate();
  const token = useLinkToken(paths.reset);
  const [password, setPassword] = useState("");
  const form = useSubmit(async () => {
    if (password.length < MIN_PASSWORD) throw formProblem(`Choose a password of at least ${MIN_PASSWORD} characters.`);
    await api.reset(token!, password);
    end("Your password is changed. Sign in with the new one.");
    navigate(paths.signin, { replace: true });
  });

  return (
    <AuthCard title="Choose a new password" foot={<Link to={paths.signin}>Back to sign in</Link>}>
      {token ? (
        <form className="stack" onSubmit={form.submit} noValidate>
          <FormError problem={form.problem} />
          <Field label="New password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" help={`At least ${MIN_PASSWORD} characters.`} autoFocus />
          <Button variant="primary" large type="submit" busy={form.busy}>
            Save the password
          </Button>
        </form>
      ) : (
        <p>
          This link is not complete. <Link to={paths.forgot}>Ask for a new one</Link>.
        </p>
      )}
    </AuthCard>
  );
}
