/// <reference types="vite/client" />
declare const __APP_NAME__: string;
interface ImportMetaEnv {
  /** "1" in the web build (`vite build --mode web`): the page is served by a Clipkit server. */
  readonly VITE_CLIPKIT_WEB?: string;
  /** "1" builds the founder's music features (see lib/flags.ts); anything else is the public build. */
  readonly VITE_CLIPKIT_MUSIC?: string;
}
