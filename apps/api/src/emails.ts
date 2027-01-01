// The emails Clipkit sends, each as plain text and as simple HTML made from the same words. No pictures, no web fonts,
// nothing loaded from anywhere (so nothing tells when a mail is opened), and every link is to the website (`APP_URL`).

export interface Email {
  subject: string;
  text: string;
  html: string;
}

/** A paragraph, or a link shown as a button with its address under it (`quiet`: as a small line at the foot). */
type Block = string | { label: string; path: string; quiet?: boolean };

const ENTITIES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
export const escapeHtml = (value: string): string => value.replace(/[&<>"]/g, (mark) => ENTITIES[mark]!);

const paragraph = (inner: string, style = "") => `<p style="margin:0 0 16px;font-size:15px;line-height:1.5;${style}">${inner}</p>`;

function write(appUrl: string, subject: string, blocks: Block[]): Email {
  const site = appUrl.replace(/\/$/, "");
  const text = blocks.map((block) => (typeof block === "string" ? block : `${block.label}:\n${site}${block.path}`)).join("\n\n");
  const body = blocks
    .map((block) => {
      if (typeof block === "string") return paragraph(escapeHtml(block));
      const url = escapeHtml(site + block.path);
      if (block.quiet) return paragraph(`<a href="${url}" style="color:#52525b">${escapeHtml(block.label)}</a>`, "margin-top:24px;font-size:13px");
      return (
        paragraph(
          `<a href="${url}" style="display:inline-block;padding:12px 20px;border-radius:8px;background:#18181b;color:#ffffff;font-weight:600;text-decoration:none">${escapeHtml(block.label)}</a>`,
        ) + paragraph(`<a href="${url}" style="color:#52525b;word-break:break-all">${url}</a>`, "font-size:13px")
      );
    })
    .join("\n");
  const html = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${escapeHtml(subject)}</title></head>
<body style="margin:0;padding:24px;background:#f4f4f5;color:#18181b;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif">
<div style="max-width:480px;margin:0 auto;padding:32px;border-radius:12px;background:#ffffff">
${paragraph("Clipkit", "font-size:20px;font-weight:700")}
${body}
</div>
</body>
</html>
`;
  return { subject, text: `${text}\n\nClipkit`, html };
}

export const verifyEmail = (appUrl: string, token: string) =>
  write(appUrl, "Confirm your email for Clipkit", [
    "Open this link and type the password you chose, to confirm your email address. It works for 24 hours.",
    // After `#`, which browsers do not send, so the token is in no server's log.
    { label: "Confirm your email", path: `/verify#token=${token}` },
    "If you did not make a Clipkit account, ignore this email.",
  ]);

export const resetEmail = (appUrl: string, token: string) =>
  write(appUrl, "Set a new Clipkit password", [
    "Open this link to choose a new password. It works for 30 minutes.",
    { label: "Set a new password", path: `/reset#token=${token}` },
    "If you did not ask for this, ignore this email: your password stays as it is.",
  ]);

export const alreadyHaveAccountEmail = (appUrl: string) =>
  write(appUrl, "You already have a Clipkit account", [
    "Somebody, probably you, tried to sign up with this address. You already have an account.",
    { label: "Sign in", path: "/signin" },
    { label: "Forgot your password", path: "/forgot" },
    "If it was not you, there is nothing to do: nothing about your account has changed.",
  ]);

export const accountDeletedEmail = (appUrl: string) =>
  write(appUrl, "Your Clipkit account is deleted", [
    "Your Clipkit account is closed, and your uploads and clips are being deleted. This cannot be undone.",
    "We keep a record of credits and costs for our books.",
    "If you did not do this, somebody had your password or a browser you were signed in on. Change that password wherever else you use it.",
    { label: "Clipkit", path: "/" },
  ]);

/** The end of a job somebody waited for (src/ready.ts). Nothing of the video is in it, not even its title. */
export const readyEmail = (appUrl: string, job: { jobId: string; whole: boolean; clips: number; failed: boolean; refunded: number; unsubscribe: string }) => {
  const { whole, clips, failed, refunded } = job;
  const some = !whole && clips > 0;
  const subject = failed
    ? whole
      ? "Your video could not be edited"
      : some
        ? "Not all of your clips could be made"
        : "Your clips could not be made"
    : whole
      ? "Your video is ready"
      : some
        ? `Your clips are ready (${clips})`
        : "No clips were found in your video";
  const back = `${refunded} ${refunded === 1 ? "credit is" : "credits are"} back in your account.`;
  const words = failed
    ? `Something went wrong and we could not finish it. ${back}${some ? " The clips that were made are yours to download." : ""}`
    : whole || some
      ? "Open Clipkit to watch and download."
      : "We looked through the whole video and found nothing to make a clip of.";
  return write(appUrl, subject, [
    words,
    { label: failed ? "See what happened" : whole ? "See your video" : some ? "See your clips" : "Open Clipkit", path: `/jobs/${encodeURIComponent(job.jobId)}` },
    // After `#`, as the other links of ours that carry a token.
    { label: "Stop these emails", path: `/unsubscribe#token=${job.unsubscribe}`, quiet: true },
  ]);
};

/** To the founder. */
export const costAlertEmail = (appUrl: string, percent: number, usd: number, capUsd: number) =>
  write(appUrl, `Clipkit: ${percent}% of the daily cost cap is used`, [
    `Spent in the last 24 hours, with what running videos may still cost: ${usd.toFixed(2)} USD of ${capUsd} USD.`,
    "At 100% no new videos are taken or started. To raise the cap, set DAILY_COST_CAP_USD.",
  ]);

/** To the founder. */
export const mailAlertEmail = (appUrl: string, sent: number, cap: number) =>
  write(appUrl, "Clipkit: the daily limit of emails is nearly used", [
    `Sent in the last 24 hours: ${sent} of ${cap}.`,
    "At the limit nobody can confirm an address or reset a password. To raise it, set MAIL_DAILY_CAP.",
  ]);

/** To the founder. */
export const signupCreditsAlertEmail = (appUrl: string, given: number, cap: number) =>
  write(appUrl, "Clipkit: the daily limit of welcome credits is reached", [
    `Given in the last 24 hours: ${given} of ${cap} credits.`,
    "Accounts confirmed now get none; give them by hand (admin credits grant), or set SIGNUP_CREDITS_DAILY_CAP.",
  ]);

/** To the founder: something is wrong. `lines` are counts and our own words only. */
export const alertEmail = (appUrl: string, subject: string, lines: string[]) =>
  write(appUrl, `Clipkit: ${subject}`, [...lines, "What to do is in docs/monitoring.md."]);

/** To the founder, once a day. */
export const summaryEmail = (appUrl: string, headline: string, lines: string[]) =>
  write(appUrl, `Clipkit: the last 24 hours, ${headline}`, lines);
