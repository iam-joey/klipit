import { has } from "./cloud";

/**
 * Build flags. The public build has no music: the song folder, mood music, the song card and the Music switches are all hidden unless the app is built
 * with `VITE_CLIPKIT_MUSIC=1` (the founder's own build, together with the engine's `private-music` cargo feature). A function, not a constant, so a test can turn it on.
 * Cloud never has music.
 */
export const musicEnabled = (): boolean => import.meta.env.VITE_CLIPKIT_MUSIC === "1" && has("music");
