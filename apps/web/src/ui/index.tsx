// The small set of parts every screen is built from. Screens never style things by hand: they use these.

import { useId, useState, type ButtonHTMLAttributes, type ReactNode } from "react";
import type { Problem } from "../bridge/types";
import "./styles.css";

export function Spinner() {
  return <span className="spinner" role="progressbar" aria-label="Working" />;
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "secondary" | "primary" | "plain" | "danger";
  large?: boolean;
  /** Shows a spinner and stops the button being pressed again while it works. */
  busy?: boolean;
};

export function Button({ variant = "secondary", large, busy, className, children, disabled, ...rest }: ButtonProps) {
  const classes = ["btn", variant === "secondary" ? "" : variant, large ? "large" : "", className ?? ""].filter(Boolean).join(" ");
  return (
    <button type="button" className={classes} disabled={disabled || busy} {...rest}>
      {busy ? <span className="spinner" aria-hidden /> : null}
      {children}
    </button>
  );
}

export function Card({ children, className, inert }: { children: ReactNode; className?: string; /** Shown, and nothing in it can be used. */ inert?: boolean }) {
  return (
    <section className={`card ${className ?? ""}`} inert={inert}>
      {children}
    </section>
  );
}

export function ProgressBar({ value, tone = "accent", label }: { value: number; tone?: "accent" | "paused" | "stuck"; label?: string }) {
  const clamped = Math.max(0, Math.min(100, value));
  return (
    <div className={`bar ${tone === "accent" ? "" : tone}`} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(clamped)} aria-label={label}>
      <span style={{ width: `${clamped}%` }} />
    </div>
  );
}

export type TickState = "todo" | "working" | "done" | "problem";

/** The circle at the start of a line that has to be ticked. */
export function Tick({ state }: { state: TickState }) {
  if (state === "working") {
    return (
      <span className="tick working" aria-label="Checking">
        <Spinner />
      </span>
    );
  }
  const label = { todo: "Not done yet", done: "Done", problem: "Needs attention" }[state];
  return (
    <span className={`tick ${state}`} role="img" aria-label={label}>
      {state === "done" ? (
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
          <path d="M2.5 7.5l3 3 6-7" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      ) : state === "problem" ? (
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
          <path d="M7 3v5M7 10.6v.2" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
        </svg>
      ) : null}
    </span>
  );
}

export function Badge({ children, tone, title }: { children: ReactNode; tone?: "good" | "warn" | "plain"; title?: string }) {
  return (
    <span className={`badge ${tone ?? ""}`} title={title}>
      {children}
    </span>
  );
}

/**
 * The one way of showing an error: a short plain message, what the person can do, and a Details link for the
 * technical text. It reads the engine's Problem directly: message, fix, detail.
 */
export function ErrorNotice({ problem, tone = "error" }: { problem: Problem; tone?: "error" | "warn" }) {
  return (
    <div className={`notice ${tone === "error" ? "error" : ""}`} role="alert">
      <div className="notice-title">{problem.message}</div>
      {problem.fix ? <div>{problem.fix}</div> : null}
      <Reference problem={problem} />
      <DetailsToggle problem={problem} />
    </div>
  );
}

export function Reference({ problem }: { problem: Problem }) {
  return problem.reference ? <div className="muted small selectable">Reference: {problem.reference}</div> : null;
}

/** The "Details" link, and under it the technical text, which is the engine's `detail` and its code. */
export function DetailsToggle({ problem }: { problem: Problem }) {
  const [open, setOpen] = useState(false);
  const detailId = useId();
  const technical = [problem.detail, `code: ${problem.code}${problem.subject ? ` · ${problem.subject}` : ""}`].filter(Boolean).join("\n");
  return (
    <div>
      <button type="button" className="link small" aria-expanded={open} aria-controls={detailId} onClick={() => setOpen(!open)}>
        {open ? "Hide details" : "Details"}
      </button>
      {open ? (
        <div id={detailId} className="details selectable" style={{ marginTop: 6 }}>
          {technical}
        </div>
      ) : null}
    </div>
  );
}

export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (next: boolean) => void; label: string; disabled?: boolean }) {
  return <button type="button" role="switch" aria-checked={checked} aria-label={label} className="switch" disabled={disabled} onClick={() => onChange(!checked)} />;
}

export function Setting({ title, help, children }: { title: string; help?: ReactNode; children?: ReactNode }) {
  return (
    <div className="setting">
      <div className="label">
        <strong>{title}</strong>
        {help ? <span className="muted small">{help}</span> : null}
      </div>
      <div className="control">{children}</div>
    </div>
  );
}

export function PageHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <header className="page-header">
      <h1>{title}</h1>
      {children ? <p className="muted">{children}</p> : null}
    </header>
  );
}
