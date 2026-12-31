import { Link, useLocation } from "react-router-dom";
import { AuthCard } from "./form";
import { paths } from "./paths";

/** After the sign-up form. The account can be signed in to once the emailed link is used. */
export function CheckEmail() {
  const email = (useLocation().state as { email?: string } | null)?.email;
  return (
    <AuthCard title="Check your email" foot={<Link to={paths.signin}>Back to sign in</Link>}>
      <p>
        We sent a link to {email ? <strong>{email}</strong> : "your email address"}. Press it and type your password to confirm the address.
      </p>
      <p className="muted small">
        Nothing after a few minutes? Look in the spam folder, or{" "}
        <Link to={paths.forgot} state={{ email }}>
          get a new link
        </Link>
        : choosing a password with it confirms your address too.
      </p>
    </AuthCard>
  );
}
