// A tiny static file server for the dev page and the browser comparison: serves this package's folder.
import { createReadStream, existsSync, readdirSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';

const root = join(import.meta.dirname, '..');
const types = { '.html': 'text/html', '.js': 'text/javascript', '.json': 'application/json', '.ttf': 'font/ttf', '.png': 'image/png' };

export function serve(port = 0) {
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? '/', 'http://localhost');
    if (url.pathname === '/api/clips') {
      // (`lead.json` is not a clip: it holds the cases of whether a clip opens with its best moment.)
      const folder = join(root, 'test/fixtures');
      response.setHeader('content-type', 'application/json');
      response.end(JSON.stringify(readdirSync(folder).filter((file) => file.endsWith('.json') && file !== 'lead.json').map((file) => `/test/fixtures/${file}`)));
      return;
    }
    const path = normalize(join(root, decodeURIComponent(url.pathname === '/' ? '/dev/index.html' : url.pathname)));
    if (!path.startsWith(root) || !existsSync(path) || !statSync(path).isFile()) {
      response.statusCode = 404;
      response.end('not found');
      return;
    }
    response.setHeader('content-type', types[extname(path)] ?? 'application/octet-stream');
    createReadStream(path).pipe(response);
  });
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve({ server, port: server.address().port })));
}
