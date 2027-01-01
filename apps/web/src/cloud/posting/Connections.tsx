// The accounts clips can be posted to, on the Account page: connect, connect again, disconnect.

import { useCallback, useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { APP_NAME } from "../../lib/steps";
import { toProblem } from "../../lib/problem";
import type { Problem } from "../../bridge/types";
import { Button, Card, Setting } from "../../ui";
import { Dialog } from "../../ui/Dialog";
import { FormError, useSubmit } from "../form";
import { goTo } from "../goTo";
import { useServices } from "../services";
import { PLATFORM_NAMES, type Platform, type Social, type SocialAccount } from "./api";

/** What the login's way back says (`?social=`). */
const RESULTS: Record<string, string> = {
  connected: "The account is connected.",
  refused: "You did not allow it, so nothing was connected.",
  permission: "Something needed was not allowed, so nothing was connected. Try again and allow all of it. YouTube also needs a channel, and Facebook a Page.",
  full: "You have the most accounts that can be kept. Disconnect one first.",
  signin: "Your session had ended. Connect the account again.",
  failed: "The account could not be connected. Try again.",
};

/** `open`: posting is switched on somewhere. Off, it still shows what is connected, so that it can be disconnected. */
export function Connections({ open }: { open: boolean }) {
  const { posting } = useServices();
  const [query] = useSearchParams();
  const result = RESULTS[query.get("social") ?? ""];
  const [social, setSocial] = useState<Social | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const load = useCallback(() => {
    posting?.social().then(setSocial, (thrown) => setProblem(toProblem(thrown)));
  }, [posting]);
  useEffect(load, [load]);

  const [going, setGoing] = useState<Platform | null>(null);
  async function start(platform: Platform) {
    setGoing(platform);
    setProblem(null);
    try {
      goTo((await posting!.connect(platform)).url);
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
    setGoing(null);
  }

  const [leaving, setLeaving] = useState<SocialAccount | null>(null);
  const disconnect = useSubmit(async () => {
    await posting!.disconnect(leaving!.id);
    setLeaving(null);
    load();
  });
  const close = () => {
    disconnect.setProblem(null);
    setLeaving(null);
  };

  if (!posting || (!open && !social?.accounts.length)) return null;
  return (
    <Card>
      <h2 className="card-title">Posting</h2>
      <p className="muted small">{open ? `Connect an account to post your clips there from ${APP_NAME}. Nothing is posted unless you ask.` : "Posting is switched off for now. You can still disconnect an account."}</p>
      {result ? (
        <div className="notice" role="status">
          {result}
        </div>
      ) : null}
      {social?.accounts.map((account) => (
        <Setting key={account.id} title={account.name} help={account.reconnect ? `${PLATFORM_NAMES[account.platform]}: the login stopped working. Connect it again.` : PLATFORM_NAMES[account.platform]}>
          <Button onClick={() => setLeaving(account)} aria-label={`Disconnect ${account.name}`}>
            Disconnect
          </Button>
        </Setting>
      ))}
      <div className="row post-connect">
        {social?.platforms.map((platform) => (
          <Button key={platform} busy={going === platform} onClick={() => void start(platform)}>
            Connect {PLATFORM_NAMES[platform]}
          </Button>
        ))}
      </div>
      {social?.platforms.includes("youtube") ? (
        <p className="muted small">
          Connecting YouTube means you agree to the{" "}
          <a href="https://www.youtube.com/t/terms" target="_blank" rel="noreferrer">
            YouTube Terms of Service
          </a>
          . See the{" "}
          <a href="https://policies.google.com/privacy" target="_blank" rel="noreferrer">
            Google Privacy Policy
          </a>
          . You can also remove access in your{" "}
          <a href="https://myaccount.google.com/permissions" target="_blank" rel="noreferrer">
            Google account
          </a>
          .
        </p>
      ) : null}
      <FormError problem={problem} />
      {leaving ? (
        <Dialog title={`Disconnect ${leaving.name}?`} onClose={close}>
          <p>Posts waiting for this account are canceled, and its list of posts here is removed. What is already posted stays on {PLATFORM_NAMES[leaving.platform]}.</p>
          <FormError problem={disconnect.problem} />
          <div className="dialog-actions">
            <Button onClick={close}>Keep it</Button>
            <Button variant="danger" busy={disconnect.busy} onClick={() => void disconnect.submit()}>
              Disconnect
            </Button>
          </div>
        </Dialog>
      ) : null}
    </Card>
  );
}
