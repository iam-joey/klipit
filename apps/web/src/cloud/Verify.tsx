import { useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { Button, Spinner } from "../ui";
import { track } from "./analytics";
import { AuthCard, FormError, formProblem } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { useLinkToken } from "./useLinkToken";

/** The page an email's verification link opens. */
export function Verify() {
  const { api } = useServices();
  const navigate = useNavigate();
  const token = useLinkToken(paths.verify);
  const [done, setDone] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const sent = useRef(false);

  useEffect(() => {
    if (sent.current) return;
    sent.current = true;
    if (!token) return setProblem(formProblem("This link is not complete. Open the one in your email again."));
    api.verify(token).then(
      () => {
        track("verified");
        setDone(true);
      },
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [api, token]);

  return (
    <AuthCard title={done ? "Email verified" : problem ? "That did not work" : "Verifying your email"}>
      {problem ? (
        <>
          <FormError problem={problem} />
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
        <Spinner />
      )}
    </AuthCard>
  );
}
