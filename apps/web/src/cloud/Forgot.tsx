import { useState } from "react";
import { Link } from "react-router-dom";
import { Button } from "../ui";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";

export function Forgot() {
  const { api } = useServices();
  const [email, setEmail] = useState("");
  const [sentTo, setSentTo] = useState<string | null>(null);
  const form = useSubmit(async () => {
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) throw formProblem("Enter your email address, like name@example.com.");
    await api.forgot(email.trim());
    setSentTo(email.trim());
  });

  return (
    <AuthCard title="Forgot your password?" foot={<Link to={paths.signin}>Back to sign in</Link>}>
      {sentTo ? (
        <p role="status">
          If there is an account for <strong>{sentTo}</strong>, we sent it a link to choose a new password.
        </p>
      ) : (
        <form className="stack" onSubmit={form.submit} noValidate>
          <FormError problem={form.problem} />
          <Field label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" autoCapitalize="none" spellCheck={false} autoFocus />
          <Button variant="primary" large type="submit" busy={form.busy}>
            Send the link
          </Button>
        </form>
      )}
    </AuthCard>
  );
}
