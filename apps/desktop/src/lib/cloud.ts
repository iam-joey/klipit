/**
 * Clipkit Cloud mode, in one place. The web build runs against one of three things: the desktop app's own engine (never cloud), a
 * self-hosted `clipkit-server` (token gate, the machine's files), or the Cloud gateway (accounts, uploads and downloads only).
 * Everything that differs between them asks `has("<feature>")` here, so the rule lives in this file and nowhere else.
 */

let cloud = false;

/** True when the page is served by the Cloud gateway (found by `detectCloud`, or reported by the worker's settings). */
export const isCloud = (): boolean => cloud;

export function setCloud(on: boolean): void {
  cloud = on;
}

/**
 * Touch point with the worker: `get_settings` reports `mode: "cloud" | "local"`. Anything but "cloud" leaves the page as it was found,
 * so a self-hosted server (which sends no mode) is never turned into a cloud page by accident.
 */
export function noteServerMode(mode: string | undefined | null): void {
  if (mode === "cloud") cloud = true;
}

/** What only makes sense when the server's files are the person's own machine. All of these are hidden in Cloud. */
export type LocalFeature =
  /** Folder / file pickers and typed paths on the server (the "Folder on the server" dialog). */
  | "localPaths"
  /** "Show in Finder" and "folder X" buttons. */
  | "reveal"
  /** Choosing where exports are saved. */
  | "exportFolder"
  /** Choosing, setting up or adding keys for the AI and speech models. */
  | "aiSetup"
  /** Speech models that run on the machine (the Library screen) and the first-run checklist. */
  | "localModels"
  /** Hints to sign in to Claude Code or Codex. */
  | "toolSignIn"
  /** How many videos are rendered at once on this machine. */
  | "machineLoad"
  /** The music folder and the song options (the public build has none; Cloud never does). */
  | "music";

export const has = (_feature: LocalFeature): boolean => !cloud;
