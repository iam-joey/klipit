// Stands in for Modal's `start_job`: it takes the call, remembers it and does nothing, so that the tests drive the events
// themselves. Point the API's MODAL_START_URL at `http://127.0.0.1:<port>/start_job`.
import { createServer } from 'node:http';

export function startFakeModal(port = 0) {
  const calls = [];
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => (body += chunk));
    request.on('end', () => {
      response.setHeader('content-type', 'application/json');
      if (request.method === 'GET' && request.url === '/__calls') return response.end(JSON.stringify(calls));
      try {
        calls.push({ authorization: request.headers.authorization ?? '', payload: JSON.parse(body) });
        response.end('{"ok":true}');
      } catch {
        response.statusCode = 400;
        response.end('{}');
      }
    });
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => resolve({ url: `http://127.0.0.1:${server.address().port}`, calls, close: () => server.close() }));
  });
}
