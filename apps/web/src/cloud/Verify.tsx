import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { CloudError } from "../bridge/cloudApi";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { Button } from "../ui";
import { track } from "./analytics";
import { AuthCard, Field, FormError, formProblem, useSubmit } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useLinkToken } from "./useLinkToken";

/**
 * The page an email's verification link opens. The password chosen at sign-up is asked for again, so that opening the link (a mail scanner,
 * or someone else's sign-up with this address) confirms nothing by itself.
 */
export function Verify() {
  const { api } = useServices();
  const navigate = useNavigate();
  const token = useLinkToken(paths.verify);
  const [password, setPassword] = useState("");
  const [done, setDone] = useState(false);
  const [dead, setDead] = useState<Problem | null>(token ? null : formProblem("This link is not complete. Open the one in your email again."));
  const form = useSubmit(async () => {
    if (!password) throw formProblem("Type the password you chose when you signed up.");
    try {
      await api.verify(token!, password);
    } catch (thrown) {
      if (thrown instanceof CloudError && thrown.code === "bad_token") return setDead(toProblem(thrown));
      throw thrown;
    }
    track("verified");
    setDone(true);
  });

  return (
    <AuthCard title={done ? "Email verified" : dead ? "That did not work" : "Confirm your email"}>
      {dead ? (
        <>
          <FormError problem={dead} />
          <Link to={paths.signin}>Go to sign in</Link>
        </>
      ) : done ? (
        <>
          <p>Your account is ready. Sign in to start.</p>
          <Button variant="primary" large onClick={() => navigate(paths.signin)}>
            Sign in
          </Button>
        </>
      ) : (
        <form className="stack" onSubmit={form.submit} noValidate>
          <FormError problem={form.problem} />
          <Field label="Password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" help="The one you chose when you signed up." autoFocus />
          <Button variant="primary" large type="submit" busy={form.busy}>
            Confirm
          </Button>
          <p className="small">
            <Link to={paths.forgot}>I do not remember it</Link>
          </p>
        </form>
      )}
    </AuthCard>
  );
}
