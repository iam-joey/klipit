// The quick look of a clip (see the engine's `preview`): where the window plays it from.

import type { Bridge, QuickLook } from "../bridge/types";
import { versioned } from "./platform";

/** The address to play a quick look from. The file is the same after every edit, so the version in the address is what makes the
 * window ask for the new picture instead of showing the one it has in its cache. */
export function lookSource(bridge: Pick<Bridge, "assetUrl">, look: QuickLook): string {
  return versioned(bridge.assetUrl(look.file), look.version);
}

/** What to say about a look, for a status line: "Updated in 0.6 s (1 of 16 pieces)". */
export function lookSummary(look: QuickLook): string {
  if (look.unchanged) return "Nothing changed";
  return `Updated in ${look.timings.total.toFixed(1)} s (${look.made} of ${look.pieces} pieces)`;
}
