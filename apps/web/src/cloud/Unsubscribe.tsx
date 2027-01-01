import { useState } from "react";
import { Link } from "react-router-dom";
import { Button } from "../ui";
import { AuthCard, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useLinkToken } from "./useLinkToken";

/** The link at the foot of a "your video is ready" email. One press, signed in or not: a mail scanner that opens it changes nothing. */
export function Unsubscribe() {
  const { api } = useServices();
  const token = useLinkToken(paths.unsubscribe);
  const [done, setDone] = useState(false);
  const form = useSubmit(async () => {
    await api.unsubscribe(token!);
    setDone(true);
  });

  return (
    <AuthCard title={done ? "Emails switched off" : "Stop these emails?"}>
      {done ? (
        <p role="status">We will not email you when a video is ready. You can switch this on again on your Account page.</p>
      ) : token ? (
        <form className="stack" onSubmit={form.submit} noValidate>
          <FormError problem={form.problem} />
          <p>You will no longer get an email when a video is ready.</p>
          <Button variant="primary" large type="submit" busy={form.busy}>
            Stop these emails
          </Button>
        </form>
      ) : (
        <FormError problem={formProblem("This link is not complete. Open the one in your email again.")} />
      )}
      <Link to={paths.account}>Go to your account</Link>
    </AuthCard>
  );
}
