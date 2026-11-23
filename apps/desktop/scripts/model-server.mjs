// A stand-in for Hugging Face, to try the speech model download without 574 MB of real model: it serves a made-up file
// of the model's name, slowly, with resume (Range) support, and can cut the connection on purpose.
//
//   node scripts/model-server.mjs [--mb 300] [--kbps 20000] [--port 8765] [--cut-after 120]
//   CLIPKIT_MODEL_SOURCE=http://127.0.0.1:8765 npm run tauri:dev
//
// `--cut-after MB` drops the first download after that many MB. `curl -X POST localhost:8765/cut` drops every download
// that is running right now. Either way the app keeps what arrived and Resume carries on from there.
import { createServer } from "node:http";

const arg = (name, fallback) => {
  const at = process.argv.indexOf(`--${name}`);
  return at > -1 ? Number(process.argv[at + 1]) : fallback;
};
const total = arg("mb", 300) * 1_000_000;
const kbps = arg("kbps", 20_000);
const port = arg("port", 8765);
let cutAfter = arg("cut-after", 0) * 1_000_000;
const live = new Set();
const chunk = Buffer.alloc(64 * 1024, 7);

createServer((request, response) => {
  if (request.method === "POST" && request.url === "/cut") {
    const count = live.size;
    live.forEach((socket) => socket.destroy());
    response.end(`cut ${count}\n`);
    return;
  }
  const range = /bytes=(\d+)-/.exec(request.headers.range ?? "");
  const from = range ? Number(range[1]) : 0;
  console.log(`${new Date().toISOString().slice(11, 19)} GET ${request.url} from byte ${from}`);
  if (from >= total) {
    response.writeHead(416, { "Content-Range": `bytes */${total}` }).end();
    return;
  }
  response.writeHead(range ? 206 : 200, { "Content-Length": total - from, ...(range ? { "Content-Range": `bytes ${from}-${total - 1}/${total}` } : {}) });
  live.add(request.socket);
  response.on("close", () => live.delete(request.socket));
  const stopAt = cutAfter > from ? cutAfter : Infinity;
  let sent = from;
  const timer = setInterval(() => {
    if (sent >= stopAt) {
      cutAfter = 0;
      clearInterval(timer);
      request.socket.destroy();
      return;
    }
    const size = Math.min(chunk.length * 4, total - sent, stopAt - sent);
    response.write(chunk.subarray(0, Math.min(size, chunk.length)));
    sent += Math.min(size, chunk.length);
    if (sent >= total) {
      clearInterval(timer);
      response.end();
    }
  }, (chunk.length / (kbps * 125)) * 1000);
  response.on("close", () => clearInterval(timer));
}).listen(port, "127.0.0.1", () => console.log(`serving a ${total / 1e6} MB model at http://127.0.0.1:${port} (${kbps} kbit/s)`));
