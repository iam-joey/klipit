// The parts the account forms share: the card on a plain page, a labelled field, and sending a form once with its error shown.

import { useId, useRef, useState, type FormEvent, type InputHTMLAttributes, type ReactNode } from "react";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { APP_NAME } from "../lib/steps";
import { ErrorNotice, Reference } from "../ui";
import { Brand } from "./Brand";
import { LegalLinks } from "./LegalLinks";

export function AuthCard({ title, lead, children, foot }: { title: string; lead?: ReactNode; children?: ReactNode; foot?: ReactNode }) {
  return (
    <div className="auth-page">
      <main className="auth-card">
        <div className="auth-brand">
          <Brand />
          {APP_NAME}
        </div>
        <h1 className="auth-title">{title}</h1>
        {lead ? <p className="muted">{lead}</p> : null}
        {children}
        {foot ? <p className="muted small auth-switch">{foot}</p> : null}
      </main>
      <LegalLinks />
    </div>
  );
}

export function Field({ label, help, ...input }: InputHTMLAttributes<HTMLInputElement> & { label: string; help?: string }) {
  const id = useId();
  return (
    <div className="labelled">
      <span>
        <label htmlFor={id}>{label}</label>
      </span>
      <input id={id} className="field auth-field" aria-describedby={help ? `${id}-help` : undefined} {...input} />
      {help ? (
        <small id={`${id}-help`} className="muted">
          {help}
        </small>
      ) : null}
    </div>
  );
}

/** A problem a form found itself, in the shape every other one has. */
export const formProblem = (message: string): Problem => ({ code: "form", message, fix: null, subject: null, detail: null });

/** The API's refusals are words for the person; its HTTP status and code are not. */
export function FormError({ problem }: { problem: Problem | null }) {
  if (!problem) return null;
  if (problem.code === "offline" || problem.code === "server_error" || problem.code === "unexpected") return <ErrorNotice problem={problem} />;
  return (
    <div className="notice error" role="alert">
      <div className="notice-title">{problem.message}</div>
      {problem.fix ? <div>{problem.fix}</div> : null}
      <Reference problem={problem} />
    </div>
  );
}

/** `submit` runs `action` once at a time; whatever it throws is kept in `problem`. */
export function useSubmit(action: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const running = useRef(false);
  async function submit(event?: FormEvent) {
    event?.preventDefault();
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }
  return { submit, busy, problem, setProblem };
}
