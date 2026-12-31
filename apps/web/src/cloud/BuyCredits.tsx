// Buying a credit pack, on the account page. Shown only while the API offers packs; Dodo's own page takes the payment, and
// the credits appear once Dodo has told the API it went through.

import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import type { Credits, Pack } from "../bridge/cloudApi";
import { creditsText } from "../lib/credits";
import { Button } from "../ui";
import { creditsChanged } from "./credits";
import { FormError, useSubmit } from "./form";
import { goTo } from "./goTo";
import { useServices } from "./services";

/** How often, and how many times, the balance is read again after coming back from paying. */
const LOOK_MS = 5000;
const LOOKS = 24;

const price = (pack: Pack) => (pack.priceCents / 100).toLocaleString("en-US", { style: "currency", currency: pack.currency });

export function BuyCredits({ credits }: { credits: Credits }) {
  const { api } = useServices();
  const [query] = useSearchParams();
  // Which button was pressed: the ref is read at once, the state draws its spinner.
  const picked = useRef("");
  const [chosen, setChosen] = useState("");
  const returned = query.get("checkout") === "returned";
  const buy = useSubmit(async () => goTo((await api.checkout(picked.current)).url));
  const choose = (pack: Pack) => {
    picked.current = pack.id;
    setChosen(pack.id);
    void buy.submit();
  };

  useEffect(() => {
    if (!returned) return;
    let left = LOOKS;
    const timer = setInterval(() => {
      creditsChanged();
      if (--left === 0) clearInterval(timer);
    }, LOOK_MS);
    return () => clearInterval(timer);
  }, [returned]);

  return (
    <>
      {returned ? <p role="status">If your payment went through, the credits show here within a few minutes.</p> : null}
      {credits.owed > 0 ? <p className="muted small">{creditsText(credits.owed)} owed after a refund or dispute. Credits you get pay that first.</p> : null}
      {credits.packs.length ? (
        <div className="stack">
          <h3>Buy credits</h3>
          <div className="dialog-actions">
            {credits.packs.map((pack) => (
              <Button key={pack.id} busy={buy.busy && chosen === pack.id} disabled={buy.busy} onClick={() => choose(pack)}>
                {creditsText(pack.credits)} for {price(pack)}
              </Button>
            ))}
          </div>
          <p className="muted small">Sold and billed by Dodo Payments, which shows any tax before you pay.</p>
          <FormError problem={buy.problem} />
        </div>
      ) : null}
    </>
  );
}
