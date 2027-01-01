// The frame of the Privacy Policy and the Terms of Service. Both are DRAFTS until a lawyer has read them. What they say
// about the product must stay true to the code: apps/api (maintenance.ts, deletion.ts, export.ts), analytics.ts,
// monitoring.ts, deploy/cloudflare/r2-lifecycle.json and docs/integrations.

import { useEffect, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { APP_NAME } from "../lib/steps";
import { Brand } from "./Brand";
import { LegalLinks } from "./LegalLinks";
import { paths } from "./paths";

/** To be filled in before publishing. */
export const COMPANY = {
  name: "[COMPANY LEGAL NAME]",
  address: "[REGISTERED ADDRESS]",
  email: "[CONTACT EMAIL]",
  date: "[EFFECTIVE DATE]",
  law: "[GOVERNING LAW AND COURTS]",
};

/** Something that must be checked or done before the page is published. */
export const Confirm = ({ children }: { children: ReactNode }) => <span className="to-confirm">[To confirm before publishing: {children}]</span>;

/** Marks wording added since the drafts were first written, for the lawyer to find. */
export const NewDraft = () => <span className="to-confirm">[Draft — lawyer to check]</span>;

export function LegalPage({ title, children }: { title: string; children: ReactNode }) {
  useEffect(() => {
    const before = document.title;
    document.title = `${title} · ${APP_NAME}`;
    return () => void (document.title = before);
  }, [title]);
  return (
    <div className="legal-page">
      <main className="legal">
        <Link className="legal-brand" to={paths.home}>
          <Brand />
          {APP_NAME}
        </Link>
        <div className="notice legal-draft" role="note">
          <div className="notice-title">DRAFT — needs lawyer review</div>
          <div>This text is not final. Parts in brackets are still to be filled in or checked.</div>
        </div>
        <h1>{title}</h1>
        <p className="muted small">Effective {COMPANY.date}.</p>
        {children}
      </main>
      <LegalLinks />
    </div>
  );
}
