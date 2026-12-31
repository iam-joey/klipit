/// <reference types="vite/client" />
declare const __APP_NAME__: string;
interface ImportMetaEnv {
  /** "1" in the web build (`vite build --mode web`): the page is served by a Clipkit server. */
  readonly VITE_CLIPKIT_WEB?: string;
  /** "1" builds the founder's music features (see lib/flags.ts); anything else is the public build. */
  readonly VITE_CLIPKIT_MUSIC?: string;
  // The rest are read by the Cloud website only (`vite --mode cloud`, src/cloud/). All are public values, and all are off when unset.
  /** Where apps/api is, when it is not on the website's own address. */
  readonly VITE_API_BASE?: string;
  /** R2's address, for the Content-Security-Policy (vite.config.ts); default any R2 account's. */
  readonly VITE_FILES_ORIGIN?: string;
  readonly VITE_TURNSTILE_SITEKEY?: string;
  readonly VITE_POSTHOG_KEY?: string;
  readonly VITE_POSTHOG_HOST?: string;
  readonly VITE_SENTRY_DSN?: string;
}
