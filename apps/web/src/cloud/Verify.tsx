import { useEffect, useRef, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { Button, Spinner } from "../ui";
import { AuthCard, FormError, formProblem } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useSession } from "./session";

/** The page an email's verification link opens. The token is taken out of the address at once, so it is not left in the history. */
export function Verify() {
  const { api } = useServices();
  const { refresh, state } = useSession();
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const [token] = useState(() => search.get("token"));
  const [done, setDone] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const sent = useRef(false);

  useEffect(() => {
    if (sent.current) return;
    sent.current = true;
    navigate(paths.verify, { replace: true });
    if (!token) return setProblem(formProblem("This link is not complete. Open the one in your email again."));
    api.verify(token).then(
      () => {
        setDone(true);
        void refresh();
      },
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [api, token, navigate, refresh]);

  const signedIn = state.kind === "in";
  return (
    <AuthCard title={done ? "Email verified" : problem ? "That did not work" : "Verifying your email"}>
      {problem ? (
        <>
          <FormError problem={problem} />
          <Link to={paths.signin}>Go to sign in</Link>
        </>
      ) : done ? (
        <>
          <p>{signedIn ? "Your account is ready." : "Your account is ready. Sign in to start."}</p>
          <Button variant="primary" large onClick={() => navigate(signedIn ? paths.home : paths.signin)}>
            {signedIn ? "Continue" : "Sign in"}
          </Button>
        </>
      ) : (
        <Spinner />
      )}
    </AuthCard>
  );
}
