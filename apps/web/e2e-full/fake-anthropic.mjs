// A local stand-in for Anthropic's Messages API (`POST /v1/messages`), for the full browser suite: the engine's real `anthropic` provider
// talks to it (CLIPKIT_ANTHROPIC_BASE_URL), so keys, requests, streaming and usage reporting are the real code paths; only the model is
// fake. It answers the questions the engine needs for picking clips the way crates/engine/src/model/fake.rs does (what kind of video; the
// clips of each window of the transcript; their ranking), refuses every other one with a 400, and answers the chat editor with a line of text.
// Never reaches any outside service. `GET /_stats` says how many requests of each kind came in.
import { createServer } from "node:http";

/** A value that satisfies `schema` as far as the engine's schemas go: what is required, the first choice of each list, the least number. */
function filled(schema) {
  if (Array.isArray(schema?.enum)) return schema.enum[0] ?? null;
  switch (schema?.type) {
    case "object": {
      const out = {};
      for (const name of schema.required ?? []) if (schema.properties?.[name]) out[name] = filled(schema.properties[name]);
      return out;
    }
    case "array":
      return Array.from({ length: schema.minItems ?? 0 }, () => (schema.items ? filled(schema.items) : null));
    case "integer":
    case "number":
      return Math.min(Math.max(7, schema.minimum ?? 0), schema.maximum ?? 7);
    case "boolean":
      return false;
    default:
      return "test";
  }
}

/** What the engine's JSON questions are answered with, or null for a question this model does not answer. */
export function answer(prompt, schema) {
  if (prompt.startsWith("What kind of video")) return { content_type: "podcast" };
  if (prompt.startsWith("Below are")) {
    const ids = prompt.split("\nid ").length - 1;
    const clips = Array.from({ length: ids }, (_, i) => {
      const id = i + 1;
      const clip = { id, hook: 5 + (id % 5), moment: 6, stands_alone: 7, energy: 8, share: 6 };
      if (prompt.includes('"on_topic"')) clip.on_topic = 2;
      return clip;
    });
    return { clips };
  }
  const lines = [];
  for (const line of (prompt.split("Transcript:\n")[1] ?? "").split("\n")) {
    const match = /^(\d+) \[([\d:.]+)\]/.exec(line.trim());
    if (!match) continue;
    lines.push([Number(match[1]), match[2].split(":").reduce((total, part) => total * 60 + Number(part), 0)]);
  }
  const item = schema?.properties?.clips?.items;
  const first = lines[1] ?? lines[0];
  if (!first || !item) return null;
  const [firstNumber, begins] = first;
  const last = [...lines].reverse().find(([, at]) => at <= begins + 36)?.[0] ?? firstNumber;
  const clip = filled(item);
  Object.assign(clip, { first: firstNumber, last, title: `Test clip from sentence ${firstNumber}`, reason: "A fixed test moment.", share_reason: "For a test." });
  if ("length_kind" in clip) clip.length_kind = "long";
  if (clip.story) clip.story.payoff = firstNumber;
  if ("keywords" in clip) clip.keywords = [{ sentence: firstNumber, words: ["test"] }];
  return { clips: [clip] };
}

const tokens = (text) => Math.max(1, Math.round(text.length / 4));

export function startFakeAnthropic(port) {
  const stats = { json: 0, chat: 0, refused: 0, keys: new Set(), requests: 0 };
  const server = createServer((request, response) => {
    if (request.method === "GET" && request.url === "/_stats") {
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ ...stats, keys: [...stats.keys] }));
      return;
    }
    if (request.method !== "POST" || !request.url?.startsWith("/v1/messages")) {
      response.statusCode = 404;
      response.end("{}");
      return;
    }
    const chunks = [];
    request.on("data", (chunk) => chunks.push(chunk));
    request.on("end", () => {
      stats.requests += 1;
      stats.keys.add(String(request.headers["x-api-key"] ?? ""));
      const body = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
      const input = JSON.stringify(body.messages ?? []).length;
      if (body.stream) {
        // The chat editor: a streamed answer of plain text (no edit tool is called).
        stats.chat += 1;
        const text = "Done. I looked at your clip and nothing needed changing.";
        response.writeHead(200, { "content-type": "text/event-stream" });
        const send = (event, data) => response.write(`event: ${event}\ndata: ${JSON.stringify({ type: event, ...data })}\n\n`);
        send("message_start", { message: { id: "msg_fake", type: "message", role: "assistant", model: body.model, usage: { input_tokens: tokens(String(input)) + 500, output_tokens: 1 } } });
        send("content_block_start", { index: 0, content_block: { type: "text", text: "" } });
        send("content_block_delta", { index: 0, delta: { type: "text_delta", text: text.slice(0, 20) } });
        send("content_block_delta", { index: 0, delta: { type: "text_delta", text: text.slice(20) } });
        send("content_block_stop", { index: 0 });
        send("message_delta", { delta: { stop_reason: "end_turn" }, usage: { output_tokens: tokens(text) } });
        send("message_stop", {});
        response.end();
        return;
      }
      const blocks = body.messages?.at(-1)?.content;
      const asked = (Array.isArray(blocks) ? blocks.filter((block) => block.type === "text").map((block) => block.text).join("") : String(blocks)) ?? "";
      const [prompt, schemaText] = asked.split("\n\nReply with one JSON object and nothing else. It must match this JSON schema:\n");
      let schema = {};
      try {
        schema = JSON.parse(schemaText ?? "{}");
      } catch {
        /* a question with no schema */
      }
      const reply = answer(prompt, schema);
      response.setHeader("content-type", "application/json");
      if (!reply) {
        stats.refused += 1;
        response.statusCode = 400;
        response.end(JSON.stringify({ type: "error", error: { type: "invalid_request_error", message: "The test model does not answer this." } }));
        return;
      }
      stats.json += 1;
      const text = JSON.stringify(reply);
      response.end(JSON.stringify({ id: "msg_fake", type: "message", role: "assistant", model: body.model, stop_reason: "end_turn", content: [{ type: "text", text }], usage: { input_tokens: tokens(asked), output_tokens: tokens(text) } }));
    });
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => resolve(server));
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const port = Number(process.argv[2] ?? process.env.FAKE_ANTHROPIC_PORT ?? 47881);
  await startFakeAnthropic(port);
  console.log(`fake Anthropic API on http://127.0.0.1:${port}`);
}
