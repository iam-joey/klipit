import type { Bridge } from "../bridge/types";

/** How long the check may take at launch before the app opens as usual. */
const LONGEST_MS = 4000;

/**
 * Whether the checklist should open by itself: the speech line or the thinking line has lost its tick (a key removed, Claude Code signed
 * out). Only what is known without the internet is asked, so it is quick; a check that fails or takes too long never keeps the app closed.
 */
export async function needsSetup(bridge: Bridge): Promise<boolean> {
  const check = Promise.all([bridge.speechSources(), bridge.checkThinking(false)]).then(([sources, thinking]) => !sources.some((source) => source.ready) || thinking.using === null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const slow = new Promise<boolean>((done) => (timer = setTimeout(() => done(false), LONGEST_MS)));
  try {
    return await Promise.race([check, slow]);
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}
