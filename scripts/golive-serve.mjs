#!/usr/bin/env node
// The test server's front on this Mac: the built website, and /api passed on to the Worker with the front's secret.
// Listens on this computer only; `tailscale serve` shares it with the tailnet. Installed and started by golive.mjs.
//   node golive-serve.mjs [config.json]   { port, host, api, web, keychain }; `config.json` beside this file when not said.
// The secret is in the Keychain (service `keychain`, account FRONT_SECRET), in no file.
import { execFileSync } from 'node:child_process';
import { createReadStream, readFileSync, realpathSync, statSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import { dirname, extname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.otf': 'font/otf',
  '.wasm': 'application/wasm',
  '.webmanifest': 'application/manifest+json',
};
// What is about one connection, what Tailscale says of who is asking (not for anyone outside), and what only the front may say.
const NOT_PASSED = /^(host|connection|keep-alive|transfer-encoding|upgrade|te|trailer|expect|forwarded|x-real-ip|x-clipkit-front|x-test-client-ip|proxy-.*|cf-.*|x-forwarded-.*|tailscale-.*)$/;
// HSTS would apply to every port of this machine's name, and shut out what else is served on it over plain http.
const NOT_RETURNED = /^(strict-transport-security|alt-svc|connection|keep-alive|transfer-encoding)$/;

/** Cloudflare Pages' `_headers`, as far as the build writes it: a path, then `Name: value` or `! Name` lines. */
export function headerRules(text) {
  const rules = [];
  for (const line of text.split('\n')) {
    if (!line.trim() || line.startsWith('#')) continue;
    if (!/^\s/.test(line)) rules.push({ path: line.trim(), set: [] });
    else if (rules.length) {
      const drop = /^\s*!\s*(\S+)/.exec(line);
      const colon = line.indexOf(':');
      if (drop) rules.at(-1).set.push([drop[1].toLowerCase(), null]);
      else if (colon > 0) rules.at(-1).set.push([line.slice(0, colon).trim().toLowerCase(), line.slice(colon + 1).trim()]);
    }
  }
  return rules;
}

export function headersFor(rules, path) {
  const headers = {};
  for (const rule of rules) {
    if (rule.path !== '/*' && rule.path !== path) continue;
    for (const [name, value] of rule.set) {
      if (value === null) delete headers[name];
      else if (!NOT_RETURNED.test(name)) headers[name] = value;
    }
  }
  return headers;
}

export function front({ port, host, api, secret, web }) {
  const root = resolve(web);
  let rules = [];
  try {
    rules = headerRules(readFileSync(join(root, '_headers'), 'utf8'));
  } catch {
    // a build without them
  }
  const upstream = new URL(api);
  const client = upstream.protocol === 'https:' ? https : http;

  function passOn(request, response, url) {
    const headers = Object.fromEntries(Object.entries(request.headers).filter(([name]) => !NOT_PASSED.test(name)));
    headers['x-clipkit-front'] = secret;
    const sent = client.request(new URL(url.pathname + url.search, upstream), { method: request.method, headers, timeout: 120_000 }, (answer) => {
      response.writeHead(answer.statusCode, Object.fromEntries(Object.entries(answer.headers).filter(([name]) => !NOT_RETURNED.test(name))));
      answer.pipe(response);
    });
    const failed = (why) => {
      console.error('the API did not answer:', why);
      if (response.headersSent) return response.destroy();
      response.writeHead(502, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ code: 'service_down', message: 'The server did not answer.' }));
    };
    sent.on('timeout', () => sent.destroy(new Error('timed out')));
    sent.on('error', (error) => failed(error.code ?? error.message));
    request.pipe(sent);
  }

  function file(path) {
    let name;
    try {
      name = join(root, decodeURIComponent(path));
    } catch {
      return null;
    }
    if (!name.startsWith(root + sep) || name === join(root, '_headers')) return null;
    try {
      return statSync(name).isFile() ? name : null;
    } catch {
      return null;
    }
  }

  return http.createServer((request, response) => {
    // Only the tailnet's name (and this machine's own): a web page that points some other name here is turned away.
    if (![host, `127.0.0.1:${port}`].includes(request.headers.host)) {
      response.writeHead(421);
      return response.end();
    }
    const url = new URL(request.url, 'http://front');
    if (url.pathname.startsWith('/api/')) return passOn(request, response, url);
    if (request.method !== 'GET' && request.method !== 'HEAD') {
      response.writeHead(405);
      return response.end();
    }
    const found = file(url.pathname) ?? join(root, 'index.html');
    response.writeHead(200, {
      'content-type': TYPES[extname(found)] ?? 'application/octet-stream',
      'cache-control': url.pathname.startsWith('/assets/') ? 'public, max-age=31536000, immutable' : 'no-cache',
      ...headersFor(rules, url.pathname),
    });
    if (request.method === 'HEAD') return response.end();
    createReadStream(found)
      .on('error', () => response.destroy())
      .pipe(response);
  });
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const config = JSON.parse(readFileSync(process.argv[2] ?? join(dirname(fileURLToPath(import.meta.url)), 'config.json'), 'utf8'));
  // Not there, or the Keychain is shut: this ends, and launchd starts it again.
  const secret = execFileSync(process.env.SECURITY_BIN ?? '/usr/bin/security', ['find-generic-password', '-s', config.keychain, '-a', 'FRONT_SECRET', '-w'], { encoding: 'utf8' }).trim();
  front({ ...config, secret }).listen(config.port, '127.0.0.1', () => console.log(`serving ${config.web} on 127.0.0.1:${config.port}`));
}
