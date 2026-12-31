import { Link, useLocation } from "react-router-dom";
import { AuthCard } from "./form";
import { paths } from "./paths";

export function CheckEmail() {
  const email = (useLocation().state as { email?: string } | null)?.email;
  return (
    <AuthCard title="Check your email" foot={<Link to={paths.signin}>Back to sign in</Link>}>
      <p>
        We sent a link to {email ? <strong>{email}</strong> : "your email address"}. Press it to finish making your account.
      </p>
      <p className="muted small">
        Nothing after a few minutes? Look in the spam folder, or <Link to={paths.signup}>sign up again</Link> with the right address.
      </p>
    </AuthCard>
  );
}
