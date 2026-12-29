// What the Home screen sends with "Find clips", and the last thing it sent (so that a blocked download can be started
// again with a file and the same choices).

import type { Cleanup, ClipCount, ClipLength, ContentType, EditStyle, FindOptions, Problem, SpokenLanguage, SwearMode } from "../bridge/types";
import { parseClock } from "./results";

export interface FindForm {
  input: string;
  /** "auto" (the start): the app tells the kind; `guessed` is what its guess says so far, for the choices that depend on the kind. */
  contentType: ContentType | "auto";
  guessed: ContentType | null;
  count: ClipCount;
  lengths: ClipLength;
  /** null: not chosen (the "Mix" button). */
  editStyle: EditStyle | null;
  minLength: string;
  maxLength: string;
  from: string;
  to: string;
  instruction: string;
  layout: string;
  style: string;
  cleanup: Cleanup;
  soundsOn: boolean;
  soundsVolume: number;
  swears: SwearMode;
  /** "" is Auto: the language is found from the sound. */
  language: SpokenLanguage | "";
  /** The full path of the person's own subtitle file; "" is none: the video is listened to. */
  subtitles: string;
}

/** What "Spoken language" in More options offers: Auto (found from the sound), English, and Hindi / Hinglish. */
export const languageChoices: { id: SpokenLanguage | ""; label: string }[] = [
  { id: "", label: "Auto" },
  { id: "en", label: "English" },
  { id: "hi", label: "Hindi / Hinglish" },
];

export const emptyForm = (soundsOn = false, soundsVolume = 1): FindForm => ({
  input: "", contentType: "auto", guessed: null, count: "auto", lengths: "both", editStyle: null, minLength: "", maxLength: "", from: "", to: "", instruction: "", layout: "", style: "", cleanup: "auto", soundsOn, soundsVolume, swears: "show", language: "", subtitles: "",
});

const bad = (message: string, fix: string): Problem => ({ code: "bad_input", message, fix, subject: null, detail: null });

/** The options to send, or what is wrong with the form in the app's one way of saying so. */
export function buildOptions(form: FindForm): { options: FindOptions } | { problem: Problem } {
  const input = form.input.trim();
  if (!input) return { problem: bad("There is no video link yet.", "Paste a video link, or choose a video file.") };
  const [from, to] = [parseClock(form.from), parseClock(form.to)];
  if (Number.isNaN(from) || Number.isNaN(to)) return { problem: bad("The part of the video needs times like 1:30.", "Type minutes and seconds, such as 12:30, or leave both empty for the whole video.") };
  if (from !== null && to !== null && to <= from) return { problem: bad("The part of the video must end after it starts.", "Make the second time later than the first.") };
  const [shortest, longest] = [form.minLength.trim() ? Number(form.minLength) : null, form.maxLength.trim() ? Number(form.maxLength) : null];
  if ([shortest, longest].some((n) => n !== null && !(n > 0))) return { problem: bad("The clip length must be a number of seconds.", "Type a number such as 20, or leave it empty.") };
  if (shortest !== null && longest !== null && longest < shortest) return { problem: bad("The longest clip is shorter than the shortest.", "Make the longest length bigger than the shortest.") };
  if (form.subtitles && !/\.(srt|vtt)$/i.test(form.subtitles.trim())) return { problem: bad("That file is not a subtitle file.", "Choose a file that ends in .srt or .vtt, or take the subtitles out to let Clipkit listen to the video.") };
  const length: FindOptions["length"] = shortest === null && longest === null ? null : [shortest ?? 20, longest ?? Math.max(60, shortest ?? 0)];
  return {
    options: {
      input, content_type: form.contentType, count: form.count, length, lengths: form.lengths, edit_style: form.editStyle, from, to,
      instruction: form.instruction.trim() || null, layout: form.layout || null, style: form.style || null,
      cleanup: form.cleanup, sounds_on: form.soundsOn, sounds_volume: form.soundsVolume, swears: form.swears, language: form.language || null,
      ...(form.subtitles ? { subtitles: form.subtitles.trim() } : {}),
    },
  };
}

let last: FindOptions | null = null;
export const rememberFind = (options: FindOptions) => void (last = options);

/** What was last sent with "Find clips", for starting the same find again. */
export const lastFind = (): FindOptions | null => last;

/** The same choices as last time with another video, or plain ones when there was no last time. */
export function findAgainWith(input: string): FindOptions {
  const built = buildOptions({ ...emptyForm(), input });
  return { ...("options" in built ? built.options : ({} as FindOptions)), ...(last ?? {}), input };
}

/** The kind the choices on Home are shown for: the one picked, or with Auto what the guess says (a podcast until it says). */
export function kindOf(form: FindForm): ContentType {
  return form.contentType === "auto" ? (form.guessed ?? "podcast") : form.contentType;
}
