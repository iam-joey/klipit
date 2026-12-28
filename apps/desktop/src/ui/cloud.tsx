// The parts that only Clipkit Cloud has: the sign-in page, the gate that shows it, and the account menu.

import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Link, Navigate, useLocation, useNavigate } from "react-router-dom";
import { AuthError, MIN_PASSWORD, signIn, signOut, signUp, useAuth, validate } from "../lib/auth";
import { markWelcomePending } from "../lib/welcome";
import { paths } from "../routes";
import { APP_NAME } from "../lib/steps";
import { Button } from "./index";

/** Email and password, with an invite code once the gateway asks for one. Signing in and making an account share the page. */
export function SignInScreen({ inviteRequired = false }: { inviteRequired?: boolean }) {
  const [mode, setMode] = useState<"signin" | "signup">("signin");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [invite, setInvite] = useState("");
  const [needsInvite, setNeedsInvite] = useState(inviteRequired);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ids = { email: useId(), password: useId(), invite: useId(), help: useId() };
  const emailField = useRef<HTMLInputElement>(null);
  useEffect(() => emailField.current?.focus(), []);

  const signup = mode === "signup";
  const switchTo = (next: typeof mode) => {
    setMode(next);
    setError(null);
  };

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    const trouble = validate(mode, email, password);
    if (trouble) return setError(trouble);
    setError(null);
    setBusy(true);
    try {
      await (signup ? signUp(email, password, invite) : signIn(email, password));
      // A new account is welcomed once, on its first visit. The gate shows the app as soon as the state says signed in.
      if (signup) markWelcomePending();
    } catch (thrown) {
      if (thrown instanceof AuthError) {
        if (thrown.needsInvite) {
          setNeedsInvite(true);
          // An invite only matters when making an account.
          setMode("signup");
        }
        setError(thrown.message);
      } else {
        setError("Something went wrong. Try again.");
      }
      setBusy(false);
    }
  }

  return (
    <div className="auth-page">
      <div className="auth-card">
        <div className="auth-brand">
          <span className="brand-mark" aria-hidden>
            <svg width="12" height="12" viewBox="0 0 12 12">
              <path d="M3.5 2l6 4-6 4z" fill="#fff" />
            </svg>
          </span>
          {APP_NAME}
        </div>
        <h1 className="auth-title">{signup ? "Create your account" : "Sign in"}</h1>
        <p className="muted">{signup ? `Make clips from your videos. Your videos stay in your account.` : `Welcome back. Sign in to see your videos.`}</p>
        <form className="stack" style={{ gap: 14 }} onSubmit={submit} noValidate>
          {error ? (
            <div className="notice error" role="alert">
              {error}
            </div>
          ) : null}
          <label className="labelled" htmlFor={ids.email}>
            <span>Email</span>
            <input id={ids.email} ref={emailField} className="field auth-field" type="email" name="email" autoComplete="email" inputMode="email" autoCapitalize="none" spellCheck={false} value={email} onChange={(event) => setEmail(event.target.value)} />
          </label>
          <label className="labelled" htmlFor={ids.password}>
            <span>Password</span>
            <input id={ids.password} className="field auth-field" type="password" name="password" autoComplete={signup ? "new-password" : "current-password"} aria-describedby={signup ? ids.help : undefined} value={password} onChange={(event) => setPassword(event.target.value)} />
          </label>
          {signup ? (
            <small id={ids.help} className="muted" style={{ marginTop: -8 }}>
              At least {MIN_PASSWORD} characters.
            </small>
          ) : null}
          {signup && needsInvite ? (
            <label className="labelled" htmlFor={ids.invite}>
              <span>Invite code</span>
              <input id={ids.invite} className="field auth-field" name="invite" autoComplete="off" autoCapitalize="none" spellCheck={false} value={invite} onChange={(event) => setInvite(event.target.value)} />
            </label>
          ) : null}
          <Button variant="primary" large type="submit" busy={busy}>
            {busy ? (signup ? "Creating account…" : "Signing in…") : signup ? "Create account" : "Sign in"}
          </Button>
        </form>
        <p className="muted small auth-switch">
          {signup ? "Already have an account? " : "New here? "}
          <button type="button" className="link" onClick={() => switchTo(signup ? "signin" : "signup")}>
            {signup ? "Sign in" : "Create an account"}
          </button>
        </p>
      </div>
    </div>
  );
}

/**
 * Cloud: the sign-in page (`/signin`) until the person is signed in, then the app, with the person taken on to where they were headed.
 * Self-hosted and desktop: the app, untouched (there is no sign-in page there). The app is remounted for each account, so one person's
 * screens are never kept for the next.
 */
export function CloudGate({ children }: { children: ReactNode }) {
  const auth = useAuth();
  const location = useLocation();
  const onSignIn = location.pathname === paths.signin;
  if (auth.kind === "signed-out") {
    if (onSignIn) return <SignInScreen inviteRequired={auth.inviteRequired} />;
    const from = `${location.pathname}${location.search}${location.hash}`;
    return <Navigate to={paths.signin} replace state={{ from }} />;
  }
  if (onSignIn && auth.kind !== "unknown") {
    const from = (location.state as { from?: string } | null)?.from;
    return <Navigate to={from && !from.startsWith(paths.signin) ? from : paths.home} replace />;
  }
  if (auth.kind === "signed-in") return <div key={auth.email} style={{ display: "contents" }}>{children}</div>;
  return <>{children}</>;
}

/** The signed-in email in the sidebar, with Sign out. Nothing in self-hosted and desktop modes. */
export function AccountMenu() {
  const auth = useAuth();
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (event: MouseEvent) => root.current && !root.current.contains(event.target as Node) && setOpen(false);
    const escape = (event: KeyboardEvent) => event.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);
  if (auth.kind !== "signed-in") return null;
  return (
    <div className="account" ref={root}>
      {open ? (
        <div className="account-menu" role="menu" aria-label="Account">
          <div className="account-email muted small" title={auth.email}>
            Signed in as <strong>{auth.email}</strong>
          </div>
          <Link role="menuitem" className="nav-item" to={paths.settings} onClick={() => setOpen(false)}>
            Settings
          </Link>
          <button
            type="button"
            role="menuitem"
            className="nav-item"
            onClick={() => {
              setOpen(false);
              // The next person to sign in starts at Home, not where this one was.
              void signOut().then(() => navigate(paths.signin, { replace: true, state: null }));
            }}
          >
            Sign out
          </button>
        </div>
      ) : null}
      <button type="button" className="nav-item account-button" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="account-avatar" aria-hidden>
          {auth.email.slice(0, 1).toUpperCase()}
        </span>
        <span className="account-name">{auth.email}</span>
      </button>
    </div>
  );
}
