// The founder's page (/admin): how the service is doing, and looking one person up to give them credits or let them make
// videos again. It is in no menu; to anyone who is not an admin it is a page that is not there. The API takes a session of
// the last 15 minutes for one person's details and for changes, so the page asks for the password again.

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { CloudError } from "../../bridge/cloudApi";
import type { Problem } from "../../bridge/types";
import { creditsText } from "../../lib/credits";
import { toProblem } from "../../lib/problem";
import { Badge, Button, Card, PageHeader, ProgressBar, Spinner } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { Field, FormError, formProblem, useSubmit } from "../form";
import { NotFound } from "../NotFound";
import { useServices } from "../services";
import { useSession } from "../session";
import type { AdminApi, Numbers, Overview, Person } from "./api";

const KINDS: Record<string, string> = {
  clips: "Clips from a video",
  edit_full: "Edit my video",
  edit: "Export of an edit",
  ai_edit: "AI edit",
  broll: "B-roll search",
  hooks: "Hooks and titles",
  faceless: "Video from an idea",
  faceless_script: "Script for an idea",
};
const SPENT_ON: Record<string, string> = { speech: "speech to text", ai: "AI", compute: "machines", proxy: "YouTube proxy", pictures: "pictures" };
const STATES: Record<string, string> = { queued: "Waiting", starting: "Working", running: "Working", done: "Done", failed: "Failed", cancelled: "Cancelled" };

const kind = (name: string) => KINDS[name] ?? name;
const usd = (amount: number) => `${amount < 0 ? "-" : ""}$${Math.abs(amount).toFixed(2)}`;
const money = (cents: number, currency: string) => `${(cents / 100).toFixed(2)} ${currency}`;
const day = (seconds: number) => new Date(seconds * 1000).toLocaleString("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
const newRef = () => `web-${crypto.randomUUID()}`;
const passwordNeeded = (thrown: unknown) => thrown instanceof CloudError && thrown.code === "password_needed";

/** A list of things counted over the last day and the last week, side by side. */
function Table({ label, rows, none }: { label: string; rows: [key: string, name: ReactNode, today: ReactNode, week: ReactNode][]; none?: string }) {
  if (!rows.length) return <p className="muted small">{none}</p>;
  return (
    <table className="admin-table">
      <thead>
        <tr>
          <th scope="col">{label}</th>
          <th scope="col">24 hours</th>
          <th scope="col">7 days</th>
        </tr>
      </thead>
      <tbody>
        {rows.map(([key, name, today, week]) => (
          <tr key={key}>
            <th scope="row">{name}</th>
            <td>{today}</td>
            <td>{week}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Card>
      <div className="stack">
        <h2 className="card-title">{title}</h2>
        {children}
      </div>
    </Card>
  );
}

function Figures({ seen, open }: { seen: Overview; open: (userId: string) => void }) {
  const { today, week, caps } = seen;
  const both = (name: string, of: (numbers: Numbers) => ReactNode): [string, ReactNode, ReactNode, ReactNode] => [name, name, of(today), of(week)];
  const spendKey = (line: Numbers["spend"][number]) => `${line.service}/${line.what}`;
  const received = (numbers: Numbers) => numbers.credits.received.map((sum) => money(sum.cents - sum.refundedCents, sum.currency)).join(", ") || money(0, "USD");
  const difference = ({ money: sums }: Numbers) => {
    const kept = sums.usedUsd - sums.costUsd;
    return sums.usedUsd > 0 ? `${usd(kept)} (${Math.round((kept / sums.usedUsd) * 100)}%)` : usd(kept);
  };
  const share = caps.capUsd > 0 ? Math.min(100, (caps.spentUsd / caps.capUsd) * 100) : 100;
  const person = (userId: string, email: string) => (
    <button type="button" className="admin-person" onClick={() => open(userId)}>
      {email}
    </button>
  );
  return (
    <>
      <Section title="People and videos">
        <p>
          Right now: {seen.now.running} being made, {seen.now.waiting} waiting.
        </p>
        <Table label="People" rows={[both("Signed up", (n) => n.signups), both("Confirmed their email", (n) => n.confirmed), both("Started a video or edit", (n) => n.active)]} />
        <Table
          label="Started"
          none="Nothing was started in the last 7 days."
          rows={week.jobs.map((job) => [job.kind, kind(job.kind), today.jobs.find((other) => other.kind === job.kind)?.made ?? 0, job.made])}
        />
      </Section>

      <Section title="What went wrong">
        <Table
          label="Reason"
          none="No failures in the last 7 days."
          rows={week.failures.map((failure) => [
            failure.code,
            <>
              {failure.reason} <span className="muted small">({failure.whose === "Either" ? "ours or the video" : failure.whose.toLowerCase()})</span>
            </>,
            today.failures.find((other) => other.code === failure.code)?.n ?? 0,
            failure.n,
          ])}
        />
        {seen.failures.length ? (
          <>
            <h3 className="admin-heading">Latest failures</h3>
            <ul className="admin-list">
              {seen.failures.map((failure, at) => (
                <li key={at}>
                  {person(failure.userId, failure.email)}
                  <span className="muted small">
                    {day(failure.at)} · {kind(failure.kind)} · {failure.reason}
                  </span>
                </li>
              ))}
            </ul>
          </>
        ) : null}
      </Section>

      <Section title="Money spent">
        <p>
          Last 24 hours against the daily limit: <strong>{usd(caps.spentUsd)}</strong> of {usd(caps.capUsd)}.
        </p>
        <ProgressBar value={share} tone={share >= 80 ? "stuck" : "accent"} label="Daily spending limit used" />
        <p className="muted small">At the limit no new videos are taken. The figure includes what videos still being made are expected to cost.</p>
        <Table
          label="Service"
          none="Nothing was spent in the last 7 days."
          rows={week.spend.map((line) => [
            spendKey(line),
            `${line.service}: ${SPENT_ON[line.what] ?? line.what}`,
            usd(today.spend.find((other) => spendKey(other) === spendKey(line))?.usd ?? 0),
            usd(line.usd),
          ])}
        />
        <p className="muted small">
          Emails in 24 hours: {caps.mails} of {caps.mailCap}. Welcome credits given: {today.credits.welcome} of {caps.welcomeCap}. YouTube links looked at: {caps.linkLooks}. One account may cost {usd(caps.userCapUsd)} a day ({usd(caps.newUserCapUsd)} with only welcome credits).
        </p>
      </Section>

      <Section title="Credits and margin">
        <Table
          label="Credits"
          rows={[
            both("Sold", (n) => n.credits.sold),
            both("Money received", received),
            both("Used", (n) => n.credits.used),
            both("Welcome credits", (n) => n.credits.welcome),
            both("Added by you", (n) => n.credits.given),
            both("Given back for failed work", (n) => n.credits.refunded),
          ]}
        />
        <Table label="Margin" rows={[both("Value of credits used", (n) => usd(n.money.usedUsd)), both("What it cost you", (n) => usd(n.money.costUsd)), both("Difference", difference)]} />
        <p className="muted small">1 credit is 1 US cent. Used credits include free ones, so the margin is not all money received. Prices are set at {seen.margin} times cost.</p>
      </Section>

      <Section title="Newest sign-ups">
        <ul className="admin-list">
          {seen.signups.map((signup) => (
            <li key={signup.userId}>
              {person(signup.userId, signup.email)}
              <span className="muted small">
                {day(signup.at)}
                {signup.confirmed ? "" : " · has not confirmed the email"}
              </span>
            </li>
          ))}
        </ul>
      </Section>
    </>
  );
}

/** Signing in again with the password: a session that is new. */
function PasswordDialog({ onDone, onClose }: { onDone: () => void; onClose: () => void }) {
  const { api } = useServices();
  const { state } = useSession();
  const [password, setPassword] = useState("");
  const send = useSubmit(async () => {
    if (state.kind !== "in") return;
    if (!password) throw formProblem("Type your password.");
    await api.signin(state.user.email, password);
    onDone();
  });
  return (
    <Dialog title="Confirm it is you" onClose={onClose}>
      <form className="stack" onSubmit={send.submit} noValidate>
        <p>Type your password again. It then holds for 15 minutes.</p>
        <Field label="Your password" type="password" autoComplete="current-password" value={password} onChange={(event) => setPassword(event.target.value)} />
        <FormError problem={send.problem} />
        <div className="dialog-actions">
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={send.busy}>
            Continue
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Adding credits, asked once more before it is done. */
function GrantForm({ admin, person, done }: { admin: AdminApi; person: Person; done: (said: string) => void }) {
  const [credits, setCredits] = useState("");
  const [reason, setReason] = useState("");
  const [asking, setAsking] = useState(false);
  // The same for a second try of the same thing, so that it cannot be given twice.
  const ref = useRef(newRef());
  const amount = Number(credits);
  const send = useSubmit(async () => {
    const answer = await admin.grant({ user: person.user.id, credits: amount, reason: reason.trim(), ref: ref.current }).catch((thrown) => {
      // The password is asked for in a box of its own; the same reference is sent on the next try.
      if (passwordNeeded(thrown)) setAsking(false);
      throw thrown;
    });
    ref.current = newRef();
    setAsking(false);
    setCredits("");
    setReason("");
    done(`Done. They now have ${creditsText(answer.balance)}.`);
  });
  const ask = useSubmit(async () => {
    if (!Number.isInteger(amount) || amount === 0) throw formProblem("Type a whole number of credits.");
    if (!reason.trim()) throw formProblem("Say why.");
    send.setProblem(null);
    setAsking(true);
  });
  const what = amount < 0 ? `Take ${creditsText(-amount)} (${usd(-amount / 100)}) from` : `Add ${creditsText(amount)} (${usd(amount / 100)}) to`;
  return (
    <form className="stack" onSubmit={ask.submit} noValidate>
      <h3 className="admin-heading">Give credits</h3>
      <Field
        label="Credits"
        help="1 credit is 1 US cent. A number with a minus takes credits back."
        inputMode="numeric"
        value={credits}
        onChange={(event) => {
          setCredits(event.target.value);
          ref.current = newRef();
        }}
      />
      <Field label="Why you are giving them" help="Kept with the record. They can see it in their data." maxLength={200} value={reason} onChange={(event) => setReason(event.target.value)} />
      <FormError problem={ask.problem} />
      <Button type="submit">Add credits</Button>
      {asking ? (
        <Dialog title="Are you sure?" onClose={() => setAsking(false)}>
          <p>
            {what} {person.user.email}?
          </p>
          <FormError problem={send.problem} />
          <div className="dialog-actions">
            <Button onClick={() => setAsking(false)}>Cancel</Button>
            <Button variant="primary" busy={send.busy} onClick={() => void send.submit()}>
              Yes, do it
            </Button>
          </div>
        </Dialog>
      ) : null}
    </form>
  );
}

function ResetForm({ admin, person, done }: { admin: AdminApi; person: Person; done: (said: string) => void }) {
  const [reason, setReason] = useState("");
  const ref = useRef(newRef());
  const send = useSubmit(async () => {
    if (!reason.trim()) throw formProblem("Say why.");
    await admin.resetUnpaid({ user: person.user.id, reason: reason.trim(), ref: ref.current });
    ref.current = newRef();
    setReason("");
    done("Done. The count of cancelled and failed videos starts again.");
  });
  return (
    <form className="stack" onSubmit={send.submit} noValidate>
      <h3 className="admin-heading">Let them make videos again</h3>
      <p className="muted small">For someone told that too many of their videos were cancelled or could not be made. It starts that count again.</p>
      <Field label="Why you are resetting it" maxLength={200} value={reason} onChange={(event) => setReason(event.target.value)} />
      <FormError problem={send.problem} />
      <Button type="submit" busy={send.busy}>
        Reset the limit
      </Button>
    </form>
  );
}

function PersonView({ admin, person, said, done }: { admin: AdminApi; person: Person; said: string | null; done: (said: string) => void }) {
  const { user, credits, jobs, history, payments } = person;
  const line = (row: Person["history"][number]) =>
    row.kind === "signup" ? "Welcome credits" : row.kind === "charge" ? "Used on a video" : row.credits === 0 ? "Limit reset" : row.credits > 0 ? "Added" : "Taken back";
  return (
    <div className="stack">
      <h3 className="admin-email">{user.email}</h3>
      <p>
        Joined {day(user.createdAt)}. {user.confirmed ? null : <Badge tone="warn">Email not confirmed</Badge>} {user.disabled ? <Badge tone="warn">Account disabled</Badge> : null}
      </p>
      <p>
        <strong>{creditsText(credits.balance)}</strong>
        {credits.held ? `, ${creditsText(credits.held)} set aside for videos being made` : ""}
        {credits.owed ? `. Owes ${creditsText(credits.owed)} after a refund or dispute` : ""}.
      </p>
      {said ? (
        <p className="notice good" role="status">
          {said}
        </p>
      ) : null}
      <GrantForm admin={admin} person={person} done={done} />
      <ResetForm admin={admin} person={person} done={done} />
      <h3 className="admin-heading">Their videos</h3>
      {jobs.length ? (
        <ul className="admin-list">
          {jobs.map((job) => (
            <li key={job.id}>
              <span className="job-title">
                {STATES[job.status] ?? job.status}: {job.title ?? kind(job.kind)}
              </span>
              <span className="muted small">
                {day(job.createdAt)} · {kind(job.kind)} · charged {creditsText(job.charged)}
                {job.refunded ? `, ${creditsText(job.refunded)} given back` : ""} · cost you {usd(job.costUsd)}
              </span>
              {job.problem ? <span className="small">{job.problem}</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted small">No videos yet.</p>
      )}
      <h3 className="admin-heading">Credit history</h3>
      <ul className="admin-list">
        {history.map((row, at) => (
          <li key={at}>
            <span>
              {row.credits > 0 ? "+" : ""}
              {row.credits} · {line(row)}
            </span>
            <span className="muted small">
              {day(row.at)}
              {row.why ? ` · ${row.why}` : ""}
            </span>
          </li>
        ))}
      </ul>
      {payments.length ? (
        <>
          <h3 className="admin-heading">Payments</h3>
          <ul className="admin-list">
            {payments.map((payment, at) => (
              <li key={at}>
                <span>
                  {money(payment.cents, payment.currency)} for {creditsText(payment.credits)}
                </span>
                <span className="muted small">
                  {day(payment.at)}
                  {payment.refundedCents ? ` · ${money(payment.refundedCents, payment.currency)} paid back` : ""}
                </span>
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </div>
  );
}

export function AdminPage() {
  const services = useServices();
  const [asking, setAsking] = useState(false);
  // Every question that is answered "confirm it is you" opens the box for the password.
  const admin = useMemo<AdminApi>(() => {
    const guarded = <T,>(answer: Promise<T>) =>
      answer.catch((thrown: unknown) => {
        if (passwordNeeded(thrown)) setAsking(true);
        throw thrown;
      });
    const api = services.admin;
    return {
      overview: () => guarded(api.overview()),
      lookup: (user) => guarded(api.lookup(user)),
      grant: (change) => guarded(api.grant(change)),
      resetUnpaid: (change) => guarded(api.resetUnpaid(change)),
    };
  }, [services]);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [missing, setMissing] = useState(false);
  const [email, setEmail] = useState("");
  const [person, setPerson] = useState<Person | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const found = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    try {
      setOverview(await admin.overview());
      setProblem(null);
    } catch (thrown) {
      if (thrown instanceof CloudError && thrown.status === 404) setMissing(true);
      else setProblem(toProblem(thrown));
    }
  }, [admin]);
  useEffect(() => void load(), [load]);

  const show = async (who: string) => {
    setSaid(null);
    setPerson(null);
    setPerson(await admin.lookup(who));
  };
  const search = useSubmit(async () => {
    if (!email.trim()) throw formProblem("Type their email address.");
    await show(email.trim());
  });
  const open = (userId: string) => {
    search.setProblem(null);
    show(userId).then(
      () => found.current?.scrollIntoView?.({ behavior: "smooth" }),
      (thrown) => search.setProblem(toProblem(thrown)),
    );
  };
  /** After a change: the person and the numbers as they are now. */
  const done = async (who: string, message: string) => {
    setSaid(message);
    try {
      setPerson(await admin.lookup(who));
    } catch (thrown) {
      search.setProblem(toProblem(thrown));
    }
    void load();
  };

  const password = asking ? (
    <PasswordDialog
      onClose={() => setAsking(false)}
      onDone={() => {
        setAsking(false);
        search.setProblem(null);
        void load();
      }}
    />
  ) : null;

  if (missing) return <NotFound />;
  if (!overview) {
    return (
      <div className="page">
        <PageHeader title="Admin" />
        {problem ? (
          <>
            <FormError problem={problem} />
            <Button onClick={() => void load()}>Try again</Button>
          </>
        ) : (
          <Spinner />
        )}
        {password}
      </div>
    );
  }
  return (
    <div className="page admin">
      <PageHeader title="Admin">How your service is doing. Only admin accounts can see this.</PageHeader>
      {problem ? <FormError problem={problem} /> : null}
      <div ref={found}>
        <Section title="Look someone up">
          <form className="stack" onSubmit={search.submit} noValidate>
            <Field label="Their email address" type="email" autoComplete="off" value={email} onChange={(event) => setEmail(event.target.value)} />
            <Button type="submit" variant="primary" busy={search.busy}>
              Look up
            </Button>
          </form>
          <FormError problem={search.problem} />
          {person ? <PersonView key={person.user.id} admin={admin} person={person} said={said} done={(message) => void done(person.user.id, message)} /> : null}
        </Section>
      </div>
      <Figures seen={overview} open={open} />
      {password}
    </div>
  );
}
