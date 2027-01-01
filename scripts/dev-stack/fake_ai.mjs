// Stand-ins for Groq and OpenRouter that take about as long as the real ones, for timing the whole product
// (`node scripts/dev-stack.mjs --timed-ai`). The engine's real clients talk to them, so requests, waits and reported costs
// go the whole way. Nothing is heard or thought: the words are a fixed script spread over the sound, and the answers are
// those of the engine's test model (crates/engine/src/model/fake.rs) and first pass (picks/stream_tests.rs).
//
// Prompt caching is charged as OpenRouter charges it for Claude: a part marked `cache_control` costs 1.25x to write and,
// for five minutes after its answer begins, little to read back.
//
// Waits (change with TIMED_AI_*): speech 1 s plus 4 s for each 10 minutes of sound; a model 1.5 s (Haiku) or 5 s (the
// others) before the answer, then 80 tokens a second for an answer as long as a real one of that kind. TIMED_AI_SENTENCE_GAP
// is the silence after each sentence (0.3 s), which "Edit my video" cuts.

import { execFile } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const number = (name, otherwise) => Number(process.env[`TIMED_AI_${name}`] ?? otherwise);
const pause = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));

const SUBJECTS = ["The first guest", "My neighbour", "A good editor", "Every small team", "The old camera", "Nobody", "Our best listener", "The new schedule", "Her sister"];
const VERBS = ["noticed", "explained", "forgot about", "kept asking about", "finally understood", "laughed at", "wrote down"];
const OBJECTS = ["the quiet start", "a very long story", "the broken microphone", "that one strange rule", "the second chapter", "a cheap blue lamp", "the loud ending", "every single number", "the missing key", "a tiny green door", "the whole garden"];
const sentence = (n) =>
  `${SUBJECTS[n % SUBJECTS.length]} ${VERBS[(n * 3 + Math.floor(n / 7)) % VERBS.length]} ${OBJECTS[(n * 5 + Math.floor(n / 11)) % OBJECTS.length]}${n % 4 === 3 ? "?" : "."}`;

/** The words of `seconds` of sound, from sentence `from` of the script on, as Groq's `verbose_json` says them. */
function heard(seconds, from) {
  const words = [];
  const segments = [];
  const text = [];
  let at = 0.2;
  for (let n = from; at < seconds; n++) {
    const parts = sentence(n).split(" ");
    for (const word of parts) {
      if (at + 0.45 > seconds) return { language: "english", text: text.join(" "), words, segments };
      words.push({ word, start: at, end: at + 0.4 });
      text.push(word);
      at += 0.45;
    }
    segments.push({ start: at - parts.length * 0.45, end: at, avg_logprob: -0.05, no_speech_prob: 0.01 });
    at += number("SENTENCE_GAP", 0.3);
  }
  return { language: "english", text: text.join(" "), words, segments };
}

/** A value that satisfies `schema` as far as the engine's schemas go (as `filled` in model/fake.rs). */
function filled(schema) {
  if (!schema) return null;
  if (schema.enum) return schema.enum[0];
  if (schema.type === "object") return Object.fromEntries((schema.required ?? []).filter((name) => schema.properties?.[name]).map((name) => [name, filled(schema.properties[name])]));
  if (schema.type === "array") return Array.from({ length: schema.minItems ?? 0 }, () => filled(schema.items));
  if (schema.type === "integer" || schema.type === "number") return Math.min(schema.maximum ?? 7, Math.max(schema.minimum ?? 0, 7));
  return schema.type === "boolean" ? false : "test";
}

function clipOf(item, first, last) {
  const clip = filled(item);
  Object.assign(clip, { first, last });
  for (const [name, value] of [["title", `Test clip from sentence ${first}`], ["reason", "A fixed test moment."], ["share_reason", "For a test."]]) {
    if (item.properties?.[name]) clip[name] = value;
  }
  if (clip.length_kind !== undefined) clip.length_kind = "long";
  if (clip.story !== undefined) clip.story.payoff = first;
  if (clip.keywords !== undefined) clip.keywords = [{ sentence: first, words: ["test"] }];
  return clip;
}

/** The kind of question, how many tokens a real answer of that kind holds (thinking included), and the answer. */
function answer(prompt, schema) {
  const proposals = [...prompt.matchAll(/^Proposed: sentences (\d+)\D+(\d+)/gm)];
  const ids = Math.max((prompt.match(/\n--- id /g) ?? []).length, (prompt.match(/\nid /g) ?? []).length);
  const item = schema?.properties?.clips?.items;
  const lines = (prompt.split("Transcript:\n")[1] ?? "")
    .split("\n")
    .map((line) => /^(\d+) \[([\d:]+)\]/.exec(line))
    .filter(Boolean)
    .map((found) => [Number(found[1]), found[2].split(":").reduce((total, part) => total * 60 + Number(part), 0)]);
  if (prompt.startsWith("What kind of video")) return ["kind", 60, { content_type: "podcast" }];
  // "Edit my video": what to cut (nothing here), then motion graphics, one offered about every ten seconds.
  if (prompt.startsWith("Tighten this recording.")) return ["tighten", 1500, filled(schema)];
  if (prompt.startsWith("Pick motion graphics.")) {
    const moments = [];
    let next = 0;
    for (const [, at, word] of prompt.matchAll(/^\[([\d.]+)\] (\d+):/gm)) {
      if (Number(at) < next || moments.length === 30) continue;
      next = Number(at) + 10;
      moments.push({ kind: moments.length % 2 ? "quote" : "side_text", from: Number(word), to: Number(word) + 4, mark: 9, lines: ["test"] });
    }
    return ["motion", 1500, { moments }];
  }
  // Only the sentences with a mis-hearing come back: few, so a short answer.
  if (schema?.properties?.fixes) return ["proofreading", 300, { fixes: [] }];
  if (prompt.includes("This is a quick first pass")) {
    const first = lines[0]?.[0] ?? 1;
    const clips = Array.from({ length: 8 }, (_, at) => first + Math.floor((at * lines.length) / 8) + 2)
      .filter((start) => start + 8 < first + lines.length)
      .map((start) => ({ first: start, last: start + 7, category: "funny", length_kind: "long", score: 5 + (Math.floor(start / 7) % 5), why: "A fixed test moment.", sponsor_or_intro: false }));
    return ["first pass", 1100, { clips }];
  }
  if (proposals.length && item) return ["final picks", 1200 + 220 * proposals.length, { clips: proposals.map((found) => clipOf(item, Number(found[1]), Number(found[2]))) }];
  if (prompt.includes("CLIP ENDS HERE")) {
    return ["endings", 700 + 60 * ids, { clips: Array.from({ length: ids }, (_, at) => ({ id: at + 1, reason: "It lands.", finished: true, end: 0, end_finishes: false })) }];
  }
  if (prompt.startsWith("Below are") && item) {
    const clips = Array.from({ length: ids }, (_, at) => ({ id: at + 1, hook: 5 + ((at + 1) % 5), moment: 6, stands_alone: 7, energy: 8, share: 6, ...(prompt.includes('"on_topic"') && { on_topic: 2 }) }));
    return ["ranking", 900 + 50 * ids, { clips }];
  }
  // The best of the opening, asked by itself: a strong clip some way in, as a real model's would be.
  if (prompt.includes("only the opening of a longer video") && item) {
    // Past five minutes: the stand-in's much alike sentences read as a teaser before that.
    const [first, begins] = lines.find(([, at]) => at >= 320) ?? lines[0];
    const clip = clipOf(item, first, [...lines].reverse().find(([, at]) => at <= begins + 36)[0]);
    for (const score of Object.keys(clip.scores ?? {})) clip.scores[score] = 9;
    return ["opening", 1500, { clips: [clip] }];
  }
  if (schema?.properties?.posts) {
    const posts = [...prompt.matchAll(/^id (\S+)$/gm)].map((found) => ({ id: found[1], post: "A fixed test line about this clip.\n\n#podcastclips" }));
    return ["captions", 40 + 165 * posts.length, { posts }];
  }
  // One model reading a window by itself.
  if (lines.length && item) {
    const [first, begins] = lines[1] ?? lines[0];
    const last = [...lines].reverse().find(([, at]) => at <= begins + 36)?.[0] ?? first;
    return ["window", 1500, { clips: [clipOf(item, first, last)] }];
  }
  return ["other", 300, filled(schema) ?? {}];
}

const seconds = (file) =>
  new Promise((done, failed) =>
    execFile("ffprobe", ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", file], (error, out) => (error ? failed(error) : done(Number(out)))),
  );

/** What a request's input costs: the marked part of its instructions is written once and read back once an answer to it began. */
function priced(asked, sent, cache) {
  const [input, output, reading] = asked.model.includes("haiku") ? [0.1, 0.5, 0.01] : [2, 10, 0.1];
  const marked = [asked.messages[0].content].flat().find((part) => part?.cache_control);
  // Under 512 tokens nothing is cached.
  const held = marked && marked.text.length >= 2048 ? Math.round(marked.text.length / 4) : 0;
  const key = held ? `${asked.model}\n${marked.text}` : "";
  const read = held && cache.get(key) > Date.now() ? held : 0;
  const written = held - read;
  return {
    cost: (tokens) => ((sent - held) * input + written * input * 1.25 + read * reading + tokens * output) / 1e6,
    details: { cached_tokens: read, cache_write_tokens: written },
    keep: () => held && cache.set(key, Date.now() + 300_000),
  };
}

/** The file of a multipart request. */
function uploaded(body, type) {
  const boundary = Buffer.from(`\r\n--${/boundary=(.+)$/.exec(type)[1]}`);
  const named = body.indexOf('filename="');
  const start = body.indexOf("\r\n\r\n", named) + 4;
  return body.subarray(start, body.indexOf(boundary, start));
}

export async function startTimedAi(port, log = () => {}) {
  let spoken = 0;
  const cache = new Map();
  const server = createServer(async (request, response) => {
    const send = (status, body) => response.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const body = Buffer.concat(chunks);
      if (request.url === "/openai/v1/models") return send(200, { data: [] });
      if (request.url === "/openai/v1/audio/transcriptions") {
        const folder = await mkdtemp(join(tmpdir(), "timed-ai-"));
        let length;
        try {
          const file = join(folder, "speech.ogg");
          await writeFile(file, uploaded(body, request.headers["content-type"]));
          length = await seconds(file);
        } finally {
          await rm(folder, { recursive: true, force: true });
        }
        const from = spoken;
        spoken += Math.ceil(length / 2);
        const wait = number("SPEECH_START", 1) + (number("SPEECH_PER_10_MIN", 4) * length) / 600;
        await pause(wait);
        log(`speech: ${Math.round(length)} s of sound, ${wait.toFixed(1)} s`);
        return send(200, heard(length, from));
      }
      if (request.url === "/api/v1/chat/completions") {
        const asked = JSON.parse(body);
        const sent = Math.round(body.length / 4);
        const charge = priced(asked, sent, cache);
        const content = asked.messages.at(-1).content;
        const text = typeof content === "string" ? content : content.filter((part) => part.type === "text").map((part) => part.text).join("");
        const [prompt, shape] = text.split("\n\nReply with one JSON object and nothing else. It must match this JSON schema:\n");
        const [step, tokens, reply] = answer(prompt, shape ? JSON.parse(shape) : null);
        const cheap = asked.model.includes("haiku");
        const start = number(cheap ? "CHEAP_START" : "STRONG_START", cheap ? 1.5 : 5);
        const wait = start + tokens / number("TOKENS_A_SECOND", 80);
        await pause(start);
        // Others can read what this one wrote from when its answer begins.
        charge.keep();
        await pause(wait - start);
        const cost = charge.cost(tokens);
        const { cached_tokens: read, cache_write_tokens: written } = charge.details;
        log(`${step}: ${asked.model}, ${sent} in (${read} cached, ${written} written), ${tokens} out, ${wait.toFixed(1)} s, $${cost.toFixed(4)}`);
        return send(200, {
          choices: [{ message: { role: "assistant", content: JSON.stringify(reply) }, finish_reason: "stop" }],
          usage: { prompt_tokens: sent, completion_tokens: tokens, total_tokens: sent + tokens, prompt_tokens_details: charge.details, cost },
        });
      }
      return send(404, { error: { message: "no such address" } });
    } catch (error) {
      log(`failed: ${error.stack}`);
      return send(500, { error: { message: "the stand-in failed" } });
    }
  });
  await new Promise((done, failed) => server.once("error", failed).listen(port, "127.0.0.1", done));
  const base = `http://127.0.0.1:${port}`;
  return {
    server,
    /** What the engine is given instead of its own test switches. */
    engineVars: {
      CLIPKIT_FAKE_SPEECH: "",
      CLIPKIT_FAKE_PICKER: "",
      CLIPKIT_GROQ_BASE_URL: `${base}/openai/v1`,
      CLIPKIT_GROQ_API_KEY: "local",
      CLIPKIT_OPENROUTER_BASE_URL: `${base}/api/v1`,
      CLIPKIT_OPENROUTER_API_KEY: "local",
    },
  };
}
