import { useEffect, useRef, useState } from "react";
import { BOOST_SETUP_SUBJECT, type AdAccount, type Boost, type BoostGoal, type BoostStatus } from "../../bridge/boost";
import type { InstagramPost, Problem } from "../../bridge/types";
import { useBridge } from "../../context";
import { COUNTRIES, DEFAULTS, GOALS, moneyText, newKey, problemWith, totalOf, totalWords } from "../../lib/boost";
import { captionStart } from "../../lib/instagram";
import { toProblem } from "../../lib/problem";
import { Button, ErrorNotice } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import "./boost.css";

const accountProblem = (account: AdAccount) => (account.status === 1 ? null : account.status === 3 ? "Unpaid balance" : account.status === 2 ? "Disabled by Meta" : "Not active");

/**
 * The Boost dialog of one posted reel. First "Set up Boost" when it is not set up (the permission login, then the ad account), then the form:
 * budget, days, audience and goal, the total in plain words, the limit, and a confirm that must be ticked. Nothing is spent until the Boost button.
 */
export function BoostDialog({ post, onClose, onStarted }: { post: InstagramPost; onClose: () => void; onStarted: (boost: Boost) => void }) {
  const bridge = useBridge();
  const [status, setStatus] = useState<BoostStatus | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [accounts, setAccounts] = useState<AdAccount[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [daily, setDaily] = useState(String(DEFAULTS.daily));
  const [days, setDays] = useState(String(DEFAULTS.days));
  const [country, setCountry] = useState(DEFAULTS.country);
  const [ageMin, setAgeMin] = useState(String(DEFAULTS.ageMin));
  const [ageMax, setAgeMax] = useState(String(DEFAULTS.ageMax));
  const [goal, setGoal] = useState<BoostGoal>(DEFAULTS.goal);
  const [agreed, setAgreed] = useState(false);
  const [capText, setCapText] = useState<string | null>(null);
  /** One key for this dialog: pressing Boost twice is one boost. */
  const key = useRef(newKey());
  const submitting = useRef(false);

  const fail = (thrown: unknown) => setProblem(toProblem(thrown));

  // What the person agreed to was an amount in one ad account's currency under one limit: another account, currency or limit is a new agreement.
  const agreement = `${status?.ad_account?.id ?? ""}|${status?.ad_account?.currency ?? ""}|${status?.cap ?? ""}|${status?.ready ?? false}`;
  useEffect(() => setAgreed(false), [agreement]);

  /** Either the ad accounts of a login that is already done, or (when that login does not work) back to the first step. */
  async function loadAccounts() {
    try {
      const found = await bridge.instagramBoostAdAccounts();
      setAccounts(found);
      setChosen((have) => have ?? found.find((account) => account.status === 1)?.id ?? null);
    } catch (thrown) {
      const found = toProblem(thrown);
      if (found.subject === BOOST_SETUP_SUBJECT) setStatus((old) => (old ? { ...old, logged_in: false, ready: false } : old));
      else setProblem(found);
    }
  }

  useEffect(() => {
    let alive = true;
    bridge
      .instagramBoostStatus()
      .then(async (found) => {
        if (!alive) return;
        setStatus(found);
        if (found.logged_in && !found.ready) await loadAccounts();
      })
      .catch((thrown) => alive && fail(thrown));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bridge]);

  async function setUp() {
    setWaiting(true);
    setProblem(null);
    try {
      const done = await bridge.instagramBoostSetUp();
      setStatus(done.status);
      setAccounts(done.ad_accounts);
      setChosen(done.ad_accounts.find((account) => account.status === 1)?.id ?? null);
    } catch (thrown) {
      const found = toProblem(thrown);
      if (found.code !== "cancelled") setProblem(found);
    } finally {
      setWaiting(false);
    }
  }

  async function choose() {
    if (!chosen) return;
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await bridge.instagramBoostChooseAccount(chosen));
    } catch (thrown) {
      fail(thrown);
    } finally {
      setBusy(false);
    }
  }

  async function saveCap() {
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await bridge.instagramBoostSetCap(Number(capText)));
      setCapText(null);
      setAgreed(false);
    } catch (thrown) {
      fail(thrown);
    } finally {
      setBusy(false);
    }
  }

  const title = "Boost this reel";
  const about = (
    <p className="muted small">
      {captionStart(post.caption, post.title)} · @{post.username}
    </p>
  );

  if (!status) {
    return (
      <Dialog title={title} onClose={onClose}>
        {problem ? <ErrorNotice problem={problem} /> : <p className="muted">Looking at how Boost is set up…</p>}
        <div className="dialog-actions">
          <Button onClick={onClose}>Close</Button>
        </div>
      </Dialog>
    );
  }

  if (!status.ready) {
    return (
      <Dialog title="Set up Boost" onClose={onClose} wide>
        <p>Boost runs a reel you posted as an Instagram ad, paid from your Meta ad account. Clipkit never boosts anything by itself: you always choose the amount and confirm first.</p>
        {!status.logged_in ? (
          <div className="stack" style={{ gap: 8 }}>
            <strong>1. Give Clipkit permission to run ads</strong>
            <p className="muted small">Facebook opens in your browser and asks for two more permissions ({status.scopes.join(" and ")}). Clipkit asks for them only here, and only when you press this button. Keep every box ticked.</p>
            <div className="row" style={{ gap: 8 }}>
              <Button variant="primary" busy={waiting} onClick={() => void setUp()}>
                Set up Boost
              </Button>
              {waiting ? <Button onClick={() => void bridge.instagramCancelConnect()}>Stop</Button> : null}
              {waiting ? <span className="muted small">Waiting for Facebook… finish the login in your browser.</span> : null}
            </div>
          </div>
        ) : (
          <div className="stack" style={{ gap: 8 }}>
            <strong>2. Choose the ad account that pays</strong>
            {accounts === null ? <p className="muted small">Looking for your ad accounts…</p> : null}
            {accounts?.length === 0 ? <p className="small">Facebook shows no ad account for you. Create one in Meta's Ads Manager (with a payment method), then press Set up Boost again.</p> : null}
            {accounts?.map((account) => (
              <label key={account.id} className="boost-goal" style={account.status === 1 ? undefined : { opacity: 0.6, cursor: "default" }}>
                <input type="radio" name="boost-account" checked={chosen === account.id} disabled={account.status !== 1} onChange={() => setChosen(account.id)} aria-label={account.name} />
                <span className="stack" style={{ gap: 1 }}>
                  <strong>{account.name}</strong>
                  <span className="muted small">
                    {account.currency} · {account.id}
                    {accountProblem(account) ? ` · ${accountProblem(account)}` : ""}
                  </span>
                </span>
              </label>
            ))}
            <div className="row" style={{ gap: 8 }}>
              <Button variant="primary" busy={busy} disabled={!chosen} onClick={() => void choose()}>
                Use this ad account
              </Button>
              <Button disabled={waiting} onClick={() => void setUp()}>
                Log in again
              </Button>
            </div>
          </div>
        )}
        {problem ? <ErrorNotice problem={problem} /> : null}
        <div className="dialog-actions">
          <Button onClick={onClose}>Close</Button>
        </div>
      </Dialog>
    );
  }

  const currency = status.ad_account?.currency ?? "";
  const form = { daily: Number(daily), days: Number(days), country, ageMin: Number(ageMin), ageMax: Number(ageMax) };
  const total = totalOf(form.daily, form.days);
  const wrong = problemWith(form, status.cap, currency, status.most_days);
  const sentence = totalWords(form.daily, form.days, currency);
  const canBoost = !wrong && total !== null && agreed && !busy;

  async function start() {
    if (!canBoost || total === null || submitting.current) return;
    submitting.current = true;
    setBusy(true);
    setProblem(null);
    try {
      const boost = await bridge.instagramBoostStart({
        post_id: post.id,
        key: key.current,
        daily: form.daily,
        days: form.days,
        goal,
        countries: [country],
        age_min: form.ageMin,
        age_max: form.ageMax,
        confirmed_total: total,
        confirmed: true,
      });
      onStarted(boost);
      onClose();
    } catch (thrown) {
      const found = toProblem(thrown);
      setProblem(found);
      if (found.subject === BOOST_SETUP_SUBJECT) setStatus({ ...status!, logged_in: false, ready: false });
      // A try that failed is over: the next press is a new one.
      key.current = newKey();
    } finally {
      submitting.current = false;
      setBusy(false);
    }
  }

  return (
    <Dialog title={title} onClose={onClose} wide>
      {about}
      <div className="boost-form">
        <div className="stack" style={{ gap: 6 }} role="radiogroup" aria-label="Goal">
          <strong>What do you want from it?</strong>
          {GOALS.map((option) => (
            <label key={option.id} className="boost-goal">
              <input type="radio" name="boost-goal" checked={goal === option.id} onChange={() => setGoal(option.id)} aria-label={option.label} />
              <span className="stack" style={{ gap: 1 }}>
                <strong>{option.label}</strong>
                <span className="muted small">{option.hint}</span>
              </span>
            </label>
          ))}
        </div>

        <div className="boost-grid">
          <label>
            <span>Daily budget ({currency})</span>
            <input className="field" type="number" min={1} step={1} inputMode="numeric" value={daily} onChange={(event) => { setDaily(event.target.value); setAgreed(false); }} aria-label="Daily budget" />
          </label>
          <label>
            <span>Days</span>
            <input className="field" type="number" min={1} max={status.most_days} step={1} inputMode="numeric" value={days} onChange={(event) => { setDays(event.target.value); setAgreed(false); }} aria-label="Days" />
          </label>
          <label>
            <span>Country</span>
            <select className="field" value={country} onChange={(event) => setCountry(event.target.value)} aria-label="Country">
              {COUNTRIES.map(([code, name]) => (
                <option key={code} value={code}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <div className="row" style={{ gap: 8, alignItems: "flex-end" }}>
            <label style={{ flex: 1 }}>
              <span>Age from</span>
              <input className="field" type="number" min={18} max={65} value={ageMin} onChange={(event) => setAgeMin(event.target.value)} aria-label="Age from" />
            </label>
            <label style={{ flex: 1 }}>
              <span>to</span>
              <input className="field" type="number" min={18} max={65} value={ageMax} onChange={(event) => setAgeMax(event.target.value)} aria-label="Age to" />
            </label>
          </div>
        </div>

        <div className="stack" style={{ gap: 4 }}>
          {status.cap !== null && capText === null ? (
            <div className="row" style={{ gap: 8 }}>
              <span className="small">
                Your limit: the most you will ever spend on one boost is <strong>{moneyText(status.cap, currency)}</strong>
                {status.cap_is_default ? " (the built-in limit)" : ""}.
              </span>
              <button type="button" className="link small" onClick={() => setCapText(String(status.cap))}>
                Change
              </button>
            </div>
          ) : (
            <div className="row" style={{ gap: 8, alignItems: "flex-end" }}>
              <label className="stack" style={{ gap: 4 }}>
                <span className="small">The most I will ever spend on one boost ({currency})</span>
                <input className="field" type="number" min={1} step={1} value={capText ?? ""} onChange={(event) => setCapText(event.target.value)} aria-label="Most per boost" />
              </label>
              <Button busy={busy} disabled={!capText} onClick={() => void saveCap()}>
                Save limit
              </Button>
              {status.cap !== null ? <Button onClick={() => setCapText(null)}>Cancel</Button> : null}
            </div>
          )}
        </div>

        <div className="boost-total" aria-live="polite">
          {sentence ? <strong>{sentence}</strong> : <span className="muted">Type a whole daily amount and the number of days.</span>}
        </div>
        {wrong ? (
          <p className="small boost-wrong" role="alert">
            {wrong}
          </p>
        ) : null}

        <label className="boost-agree">
          <input type="checkbox" checked={agreed} disabled={!!wrong || total === null} onChange={(event) => setAgreed(event.target.checked)} aria-label="I agree to spend that amount" />
          <span className="small">
            I agree that Clipkit may spend {total !== null ? `up to ${moneyText(total, currency)}` : "that amount"} from my Meta ad account ({status.ad_account?.name}) to run this ad. Nothing is spent until I press Boost.
          </span>
        </label>
        {problem ? <ErrorNotice problem={problem} /> : null}
      </div>
      <div className="dialog-actions">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" busy={busy} disabled={!canBoost} onClick={() => void start()}>
          {total !== null && !wrong ? `Boost for up to ${moneyText(total, currency)}` : "Boost"}
        </Button>
      </div>
    </Dialog>
  );
}
