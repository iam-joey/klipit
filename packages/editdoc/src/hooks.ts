// The changes the hooks panel makes: the words on the first seconds, and opening with the best moment. Each is an ordinary merge patch.

import type { Patch } from './patch.ts';
import type { EditDoc } from './types.ts';
import { HOOK_SECONDS, HOOK_TEXT, MOST_HOOK_CHARS, MOST_HOOK_WORDS } from './validate.ts';

/** How long the hook's words are on unless it is said. */
export const HOOK_ON = 2;

/** How long the hook's words are on: as long as they are now, else three seconds in the clean look and two otherwise. */
export function hookSeconds(doc: EditDoc): number {
  const to = doc.texts?.[HOOK_TEXT]?.to;
  return to && 't' in to ? to.t : doc.motionStyle?.look === 'clean' ? 3 : HOOK_ON;
}

/** `text` held to what the hook's words may be: its first words that fit. */
export function hookText(text: string): string {
  const words = text.replace(/[\p{Cc}\p{Cf}]+/gu, ' ').split(/\s+/).filter(Boolean).slice(0, MOST_HOOK_WORDS);
  while (words.length > 1 && [...words.join(' ')].length > MOST_HOOK_CHARS) words.pop();
  return [...words.join(' ')].slice(0, MOST_HOOK_CHARS).join('');
}

/** The words the video opens with; '' takes them off. */
export function hookPatch(doc: EditDoc, text: string, seconds = hookSeconds(doc)): Patch {
  const words = hookText(text);
  if (!words) return doc.texts?.[HOOK_TEXT] ? { texts: { [HOOK_TEXT]: null } } : {};
  const t = Math.min(HOOK_SECONDS.most, Math.max(HOOK_SECONDS.least, seconds));
  // (Where it is drawn is the title's room, whatever `x` and `y` say.)
  return { texts: { [HOOK_TEXT]: { kind: 'text', text: words, from: { t: 0 }, to: { t }, x: 0.5, y: 0.2 } } };
}

/** Opens the video with the best moment, or not; `{}` for a clip that names none. */
export function openingPatch(doc: EditDoc, first: boolean): Patch {
  return doc.opening ? { opening: { first: first ? true : null } } : {};
}
