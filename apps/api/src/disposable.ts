// Throwaway mail services: an address there costs nothing to make, so it gets no account and no welcome credits (A12).
// A short list of the common ones; add to it as they show up in sign-ups.
const DISPOSABLE = new Set(
  `0-mail.com 10minutemail.com 10minutemail.net 20minutemail.com 33mail.com anonaddy.me burnermail.io byom.de
  deadaddress.com discard.email discardmail.com dispostable.com dropmail.me emailfake.com emailondeck.com
  fakeinbox.com fakemail.net fakemailgenerator.com getairmail.com getnada.com guerrillamail.biz guerrillamail.com
  guerrillamail.de guerrillamail.info guerrillamail.net guerrillamail.org guerrillamailblock.com harakirimail.com
  inboxbear.com inboxkitten.com incognitomail.org jetable.org linshiyouxiang.net mail-temp.com mail.tm mail7.io
  mailcatch.com maildrop.cc mailexpire.com mailinator.com mailinator.net mailnesia.com mailnull.com mailsac.com
  minuteinbox.com mintemail.com mohmal.com moakt.com mvrht.com mytemp.email mytrashmail.com nada.email owlymail.com
  sharklasers.com spam4.me spambog.com spambox.us spamgourmet.com temp-mail.io temp-mail.org tempail.com tempinbox.com
  tempmail.com tempmail.dev tempmail.net tempmail.plus tempmailo.com tempr.email throwawaymail.com tmail.ws tmailor.com
  tmpmail.net tmpmail.org trash-mail.com trashmail.com trashmail.de trashmail.net wegwerfmail.de yopmail.com
  yopmail.fr yopmail.net`
    .split(/\s+/),
);

/** `email` is a clean address. A name under a listed domain counts too. */
export function isDisposable(email: string): boolean {
  const labels = email.slice(email.lastIndexOf("@") + 1).split(".");
  return labels.some((_, at) => DISPOSABLE.has(labels.slice(at).join(".")));
}

/**
 * The mailbox a clean address reaches, for counting only (mail goes to the address as given): without `+tag`, which most
 * services deliver to the same place, and for Gmail without dots and with one domain. One welcome for all spellings. A
 * change here gives the addresses it touches a second welcome, as only a hash of this is remembered.
 */
export function mailbox(email: string): string {
  const at = email.lastIndexOf("@");
  const name = email.slice(0, at).replace(/(?!^)\+.*/, "");
  const domain = email.slice(at + 1);
  return domain === "gmail.com" || domain === "googlemail.com" ? `${name.replaceAll(".", "")}@gmail.com` : `${name}@${domain}`;
}
