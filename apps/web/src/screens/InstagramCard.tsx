import { useCallback, useEffect, useState } from "react";
import type { InstagramAccount, InstagramStatus, Problem } from "../bridge/types";
import { useBridge } from "../context";
import { isCloud } from "../lib/cloud";
import { onInstagramLogin } from "../lib/loginChannel";
import { toProblem } from "../lib/problem";
import { Badge, Button, Card, ErrorNotice } from "../ui";

const META_APPS = "https://developers.facebook.com/apps/";

/** The round picture of an account: its profile picture when Meta gives one the window may show, else its first letter. */
export function Avatar({ account }: { account: Pick<InstagramAccount, "username" | "picture"> }) {
  const [broken, setBroken] = useState(false);
  return account.picture && !broken ? (
    <img className="avatar" src={account.picture} alt="" onError={() => setBroken(true)} />
  ) : (
    <span className="avatar" aria-hidden>
      {account.username.slice(0, 1).toUpperCase()}
    </span>
  );
}

/** The four steps, in plain words. */
function Steps({ scopes }: { scopes: string[] }) {
  return (
    <ol className="ig-steps">
      <li>
        <strong>Make a free app on Meta’s website.</strong> Press Create App, choose “Manage messaging &amp; content on Instagram” (or “Other”, then “Business”), and leave it in Development mode. Each Instagram must be a Creator or Business account linked to a Facebook Page.
      </li>
      <li>
        <strong>Add the permissions.</strong> In the app, open the Instagram setup called “API setup with Facebook login” and add: <span className="selectable ig-scopes">{scopes.join(", ")}</span>.
      </li>
      <li>
        <strong>Paste the address above</strong> into “Valid OAuth Redirect URIs” in the app’s Facebook Login settings.
      </li>
      <li>
        <strong>Copy your App ID and App Secret</strong> from the app’s Settings → Basic page into the boxes above, press Save, then Connect Instagram. Facebook opens in your browser: log in and tick every Page it lists.
      </li>
    </ol>
  );
}

/** Settings → Instagram: the Meta app's keys, the address to paste into it, how to set it up, and the connected accounts. */
export function InstagramCard() {
  const bridge = useBridge();
  const [status, setStatus] = useState<InstagramStatus | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [appId, setAppId] = useState("");
  const [secret, setSecret] = useState("");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [copied, setCopied] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [stopped, setStopped] = useState(false);

  const fail = useCallback((thrown: unknown) => setProblem(toProblem(thrown)), []);

  useEffect(() => {
    let current = true;
    bridge.instagramStatus().then(
      (found) => {
        if (!current) return;
        setStatus(found);
        setAppId(found.app_id ?? "");
        // The accounts are asked about once the screen is up: a login that stopped working shows Reconnect.
        if (found.accounts.length > 0) {
          void bridge.instagramCheckAccounts().then((accounts) => current && setStatus((now) => (now ? { ...now, accounts } : now)), () => {});
        }
      },
      (thrown) => current && fail(thrown),
    );
    return () => {
      current = false;
    };
  }, [bridge, fail]);

  // The login's last page (in the tab Facebook sent the browser to) says it is done: look at the accounts again.
  useEffect(
    () =>
      onInstagramLogin(() => {
        bridge.instagramStatus().then((found) => setStatus(found), () => {});
      }),
    [bridge],
  );

  if (!status) {
    return <Card>{problem ? <ErrorNotice problem={problem} /> : <p className="muted">Looking at Instagram…</p>}</Card>;
  }

  const keysSaved = status.app_id !== null && status.has_secret;
  const changed = appId.trim() !== (status.app_id ?? "") || secret.trim() !== "";

  async function saveKeys() {
    setSaving(true);
    setProblem(null);
    try {
      const next = await bridge.instagramSaveApp(appId, secret);
      setStatus(next);
      setSecret("");
      setSaved(true);
      setTimeout(() => setSaved(false), 2000);
    } catch (thrown) {
      fail(thrown);
    } finally {
      setSaving(false);
    }
  }

  async function connect() {
    setConnecting(true);
    setStopped(false);
    setProblem(null);
    try {
      setStatus(await bridge.instagramConnect());
    } catch (thrown) {
      const found = toProblem(thrown);
      if (found.code === "cancelled") setStopped(true);
      else setProblem(found);
    } finally {
      setConnecting(false);
    }
  }

  async function remove(id: string) {
    setRemoving(null);
    try {
      setStatus(await bridge.instagramRemoveAccount(id));
    } catch (thrown) {
      fail(thrown);
    }
  }

  return (
    <Card>
      <div className="stack" style={{ gap: 14 }}>
        <div className="stack" style={{ gap: 2 }}>
          <h3>Instagram</h3>
          <p className="muted small">Post finished clips to your Instagram accounts straight from Clipkit, with the cover and caption. It uses a free Meta app of your own, made once. Clipkit never sees your Instagram password, and your keys stay {isCloud() ? "stored encrypted on the server" : "in the server’s secret store"}.</p>
        </div>
        {status.practice ? (
          <div className="notice" role="status">
            <div className="notice-title">Practice mode</div>
            <div>A stand-in for Instagram is running inside Clipkit. The whole flow works, and nothing is posted anywhere.</div>
          </div>
        ) : null}

        <div className="ig-fields">
          <label className="ig-field">
            <span className="small">App ID</span>
            <input className="field" aria-label="App ID" inputMode="numeric" spellCheck={false} autoComplete="off" placeholder="1234567890123456" value={appId} onChange={(event) => setAppId(event.target.value)} />
          </label>
          <label className="ig-field">
            <span className="small">App Secret</span>
            <input className="field" aria-label="App Secret" type="password" spellCheck={false} autoComplete="off" placeholder={status.has_secret ? (isCloud() ? "Saved, encrypted on the server" : "Saved on the server, encrypted") : "Paste the App Secret"} value={secret} onChange={(event) => setSecret(event.target.value)} />
          </label>
          <div className="ig-save">
            <Button variant="primary" busy={saving} disabled={!changed || appId.trim() === ""} onClick={() => void saveKeys()}>
              Save
            </Button>
            <span className={`saved ${saved ? "show" : ""}`} role="status">
              {saved ? "Saved" : ""}
            </span>
          </div>
        </div>

        <div className="stack" style={{ gap: 4 }}>
          <span className="small">Paste this address into your Meta app (Valid OAuth Redirect URIs)</span>
          <div className="row" style={{ gap: 8 }}>
            <code className="field selectable ig-redirect" aria-label="Redirect address">{status.redirect_url}</code>
            <Button aria-label="Copy the redirect address" onClick={() => bridge.copyText(status.redirect_url).then(() => { setCopied(true); setTimeout(() => setCopied(false), 2000); }, fail)}>
              {copied ? "Copied" : "Copy"}
            </Button>
          </div>
          {!status.redirect_ok ? (
            <div className="notice" role="alert" aria-label="Redirect address problem">
              <div className="notice-title">This address cannot be used yet</div>
              <div>{status.redirect_problem ?? "Facebook only accepts https addresses."} See docs/self-host-https.md for the steps.</div>
            </div>
          ) : null}
        </div>

        <details className="ig-how" open={status.accounts.length === 0}>
          <summary>How to set it up: 4 steps</summary>
          <Steps scopes={status.scopes} />
          <Button onClick={() => void bridge.openUrl(META_APPS).catch(fail)}>Open Meta for Developers</Button>
        </details>

        {problem ? <ErrorNotice problem={problem} /> : null}

        <div className="row spread">
          <div className="stack" style={{ gap: 2 }}>
            <strong>{status.accounts.length === 0 ? "No Instagram account is connected" : status.accounts.length === 1 ? "1 account connected" : `${status.accounts.length} accounts connected`}</strong>
            <span className="muted small">
              {connecting ? "Waiting for Facebook… finish the login in your browser, and tick every Page it lists." : stopped ? "Stopped. Nothing was connected." : keysSaved ? "Connecting finds every Facebook Page that has an Instagram account." : "Save the App ID and App Secret first."}
            </span>
          </div>
          {connecting ? (
            <Button onClick={() => void bridge.instagramCancelConnect()}>Stop</Button>
          ) : (
            <Button variant="primary" disabled={!keysSaved || !status.redirect_ok} onClick={() => void connect()}>
              {status.accounts.length === 0 ? "Connect Instagram" : "Connect more accounts"}
            </Button>
          )}
        </div>

        {status.accounts.length > 0 ? (
          <ul className="ig-accounts" aria-label="Connected Instagram accounts">
            {status.accounts.map((account) => (
              <li key={account.ig_user_id} className="ig-account">
                <Avatar account={account} />
                <div className="stack grow" style={{ gap: 0 }}>
                  <strong>@{account.username}</strong>
                  <span className="muted small">Facebook Page: {account.page_name}</span>
                </div>
                {account.needs_reconnect ? (
                  <>
                    <Badge tone="warn" title="Instagram says this login no longer works">Needs reconnecting</Badge>
                    <Button disabled={connecting} onClick={() => void connect()}>
                      Reconnect
                    </Button>
                  </>
                ) : null}
                {account.needs_stats_reconnect && !account.needs_reconnect ? (
                  <>
                    <Badge tone="warn" title="Posting works, but this login cannot read how your reels are doing">Reconnect to see stats</Badge>
                    <Button disabled={connecting} onClick={() => void connect()}>
                      Reconnect
                    </Button>
                  </>
                ) : null}
                {removing === account.ig_user_id ? (
                  <>
                    <span className="small">Remove @{account.username}?</span>
                    <Button variant="danger" onClick={() => void remove(account.ig_user_id)}>
                      Yes, remove
                    </Button>
                    <Button variant="plain" onClick={() => setRemoving(null)}>
                      Keep
                    </Button>
                  </>
                ) : (
                  <Button variant="plain" aria-label={`Remove @${account.username}`} onClick={() => setRemoving(account.ig_user_id)}>
                    Remove
                  </Button>
                )}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </Card>
  );
}
