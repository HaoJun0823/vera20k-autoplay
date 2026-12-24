// SPDX-License-Identifier: GPL-3.0-only
// Private loopback HTTP adapter, separated from CLI startup for contract tests.
import { createServer } from 'node:http';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { parseSafeJson } from './backend.mjs';
import { ViewStream } from './view.mjs';

export function createGateway(clock, token = randomBytes(32).toString('hex')) {
  const views = new ViewStream(clock);
  const authorized = req => {
    const provided = Buffer.from(req.headers.authorization ?? '');
    const expected = Buffer.from(`Bearer ${token}`);
    return provided.length === expected.length && timingSafeEqual(provided, expected);
  };
  const send = (res, code, body) => { res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' }); res.end(JSON.stringify(body)); };
  const server = createServer({ requestTimeout: 5000, headersTimeout: 5000, maxHeaderSize: 8192 }, async (req, res) => {
    if (!authorized(req)) { send(res, 401, { error: 'unauthorized' }); return; }
    if (req.method === 'GET' && req.url === '/state') { send(res, 200, clock.status()); return; }
    if (req.method !== 'POST' || !['/request', '/view'].includes(req.url)) { send(res, 404, { error: 'not found' }); return; }
    let request;
    try {
      let size = 0; const chunks = [];
      for await (const chunk of req) {
        size += chunk.length;
        if (size > 60 * 1024) { req.destroy(); return; }
        chunks.push(chunk);
      }
      request = parseSafeJson(Buffer.concat(chunks).toString('utf8'));
      const result = req.url === '/view' ? await views.poll(request) : await clock.submit(request);
      send(res, 200, result);
    } catch (error) {
      // Do not log Authorization, request payloads, or unbounded worker text.
      const message = String(error?.message ?? 'unknown gateway error')
        .split(token).join('[redacted]').replace(/[\x00-\x1f\x7f]/g, ' ').slice(0, 512);
      const { phase, observation } = clock.status();
      const r = request?.rect;
      const rect = r && ['x', 'y', 'width', 'height'].every(k => Number.isSafeInteger(r[k]))
        ? { x: r.x, y: r.y, width: r.width, height: r.height } : undefined;
      console.error(JSON.stringify({ event: 'spatial_gateway_rejected', route: req.url,
        phase, tick: observation?.tick, map_width: observation?.map_width,
        map_height: observation?.map_height, rect, error: message }));
      if (!res.destroyed) send(res, 400, { error: message });
    }
  });
  server.maxConnections = 16;
  return { server, token };
}
