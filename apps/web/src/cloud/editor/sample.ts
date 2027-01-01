// The clip the stand-in opens: made up, about twenty seconds of a talk, with one pause already taken out.

import type { EditDoc, Word } from "@editdoc/index.ts";

const SAID = [
  "Most people think that motivation comes first. It does not.",
  "You start before you feel ready, and the feeling follows you.",
  "Do two minutes of the work today. Only two.",
  "Tomorrow it is easier, because you are already someone who started.",
];

/** Each sentence's words, spread over its four and a half seconds of the source. */
function words(): Record<string, Word> {
  const starts = [10.2, 14.8, 20.4, 25.0];
  const all = SAID.flatMap((sentence, line) => {
    const said = sentence.split(" ");
    const each = 4.4 / said.length;
    return said.map((text, index) => ({ s: Math.round((starts[line]! + index * each) * 100) / 100, e: Math.round((starts[line]! + (index + 0.85) * each) * 100) / 100, text }));
  });
  return Object.fromEntries(all.map((word, index) => [`w${index + 1}`, word]));
}

export function sampleDoc(id: string): EditDoc {
  return {
    format: "clipkit.edit",
    version: 1,
    id,
    rev: 0,
    canvas: { width: 1080, height: 1920, fps: 30 },
    assets: { main: { kind: "video", width: 1920, height: 1080, duration: 120, fps: 30 } },
    video: { order: ["s1", "s2"], segments: { s1: { asset: "main", in: 10, out: 19.4 }, s2: { asset: "main", in: 20.2, out: 29.8 } } },
    framing: { f1: { asset: "main", at: 0, layout: "speaker_focus", crop: { picture: { x: 656, y: 0, width: 608, height: 1080 } } } },
    layouts: {
      speaker_focus: {
        placement: { picture: { x: 0, y: 0, width: 1080, height: 1920 } },
        safe_zones: { title: { x: 60, y: 230, width: 960, height: 221 }, captions: { x: 60, y: 1300, width: 960, height: 301 } },
      },
    },
    captions: { style: "bold", keywords: ["motivation", "started"], words: words() },
    title: { lines: ["Start before you are ready"], highlight: [1] },
    opening: { start: 20.4, end: 24.8 },
    // What cutting the talk found: the pause that is out, and a repeat that only the strong setting takes.
    cuts: {
      c1: { in: 19.4, out: 20.2, reason: "pause", level: "light" },
      c2: { in: 23.78, out: 24.8, reason: "retake", level: "strong" },
    },
  };
}
