// Stands in for Modal, Turnstile and Resend on this machine, so that the whole API runs without any account.
// The fake engine does what the real one does from outside: reads the source from the bucket, writes the clips there and
// posts signed events. Run by itself for local development (`node e2e/fake-outside.mjs`), or used by run.mjs.
import { createHmac } from "node:crypto";
import { createServer } from "node:http";
import { pathToFileURL } from "node:url";
import { AwsClient } from "aws4fetch";

export const DEV = {
  token: "local-modal-start-token-000000000000",
  secret: "local-engine-events-secret-000000000",
  accessKeyId: "local-access-key-id",
  secretAccessKey: "local-secret-access-key",
  bucket: "clipkit-files",
};

export const USAGE_USD = 0.05;
/** What the fake `probe` says of every video. */
export const VIDEO = { durationSeconds: 600, title: "A video from the fake engine", width: 1920, height: 1080 };
const used = (costUsd) => [{ kind: "llm", provider: "fake", units: 1, costUsd }];

export async function startFake({ port = 8799, s3, apiUrl, log = () => {} }) {
  const seen = { mails: [], started: [], errors: [] };
  const r2 = new AwsClient({ accessKeyId: DEV.accessKeyId, secretAccessKey: DEV.secretAccessKey, service: "s3", region: "auto" });
  const object = (key) => `${s3}/${DEV.bucket}/${key}`;

  async function engine(job) {
    let seq = 0;
    const send = async (type, rest = {}) => {
      const body = JSON.stringify({ jobId: job.jobId, ts: Math.floor(Date.now() / 1000), seq: ++seq, type, ...rest });
      const signature = createHmac("sha256", DEV.secret).update(body).digest("hex");
      // The callback address is the API's own; only its path is used, so that any local port works.
      const url = new URL(new URL(job.callbackUrl).pathname, apiUrl);
      const response = await fetch(url, { method: "POST", headers: { "content-type": "application/json", "x-clipkit-signature": signature }, body });
      const answer = await response.json();
      if (!response.ok) throw new Error(`event ${type}: ${response.status} ${JSON.stringify(answer)}`);
      return answer;
    };
    const step = async (name, work, costUsd = 0) => {
      if ((await send("step_started", { step: name })).cancel) throw new Error("cancelled");
      await work?.();
      await send("step_done", { step: name, usage: used(costUsd) });
    };

    let source = new TextEncoder().encode("\0\0\0\x18ftypisom a clip from the fake engine");
    await step("fetch", async () => {
      if (job.source.type !== "upload") return;
      const response = await r2.fetch(object(job.source.key));
      if (!response.ok) throw new Error(`source: ${response.status}`);
      source = new Uint8Array(await response.arrayBuffer());
    });
    await step("transcript");
    await step("pick", undefined, USAGE_USD - 0.02);
    await send("step_started", { step: "render" });
    const clip = source.slice(0, 64 * 1024);
    for (const n of [1, 2]) {
      for (const [name, bytes] of [[`${n}.mp4`, clip], [`${n}.jpg`, new Uint8Array([0xff, 0xd8, 0xff, 0xd9])]]) {
        const put = await r2.fetch(object(`${job.r2Prefix}clips/${name}`), { method: "PUT", body: bytes });
        if (!put.ok) throw new Error(`clip: ${put.status} ${await put.text()}`);
      }
      await send("clip_ready", { step: "render", clip: { n, title: `Clip ${n}`, seconds: 42 }, usage: used(0.01) });
    }
    await send("step_done", { step: "render" });
    await step("finish");
    await send("done");
    log(`job ${job.jobId} done`);
  }

  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const answer = (status, body) => response.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
    if (request.url === "/turnstile") return answer(200, { success: true });
    // The watchdog's look at the engine: only POST is served, as on Modal.
    if (request.method === "GET") return answer(405, {});
    const body = chunks.length ? JSON.parse(Buffer.concat(chunks).toString()) : {};
    if (request.url === "/emails") {
      seen.mails.push({ to: body.to[0], text: body.text });
      log(`mail to ${body.to[0]}:\n${body.text}`);
      return answer(200, { id: "mail" });
    }
    if (request.url === "/probe") {
      if (request.headers.authorization !== `Bearer ${DEV.token}`) return answer(401, {});
      return answer(200, VIDEO);
    }
    if (request.url === "/start_job") {
      if (request.headers.authorization !== `Bearer ${DEV.token}`) return answer(401, {});
      seen.started.push(body);
      answer(200, {});
      engine(body).catch((error) => {
        seen.errors.push(error.message);
        log(`job ${body.jobId}: ${error.message}`);
      });
      return;
    }
    answer(404, {});
  });
  await new Promise((resolve, reject) => server.once("error", reject).listen(port, "127.0.0.1", resolve));
  return { seen, url: `http://127.0.0.1:${port}`, close: () => server.close() };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const apiUrl = process.env.API_URL ?? "http://127.0.0.1:8787";
  await startFake({ apiUrl, s3: `${apiUrl}/cdn-cgi/local/r2/s3`, log: console.log });
  console.log("fake Modal, Turnstile and Resend on http://127.0.0.1:8799");
}
