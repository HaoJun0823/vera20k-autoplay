// SPDX-License-Identifier: GPL-3.0-only
import { createServer } from 'node:http';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { parseArgs } from 'node:util';
import { NativeBackend, MatchClock, parseSafeJson } from './backend.mjs';
import { ViewStream } from './view.mjs';

const { values: args } = parseArgs({ options: {
  'play-bin': { type: 'string' }, 'ra2-dir': { type: 'string' }, map: { type: 'string' },
  seed: { type: 'string', default: '0' }, opponents: { type: 'string', default: '1' },
  difficulty: { type: 'string', default: 'hard' }, port: { type: 'string', default: '0' },
  'max-ticks': { type: 'string' }, help: { type: 'boolean' },
} });
if (args.help) {
  console.log('Usage: node tools/spatial_federation/main.mjs --play-bin PATH --ra2-dir PATH --map PATH [--seed N] [--opponents 0..7] [--difficulty hard] [--port N] [--max-ticks N]');
} else {
  const integer = (name, min, max) => {
    const raw = args[name]; const n = Number(raw);
    if (!/^\d+$/.test(raw ?? '') || !Number.isSafeInteger(n) || n < min || n > max) throw new Error(`invalid --${name}`);
    return n;
  };
  for (const name of ['play-bin', 'ra2-dir', 'map']) if (!args[name]) throw new Error(`missing --${name}`);
  const seed = integer('seed', 0, 0xffffffff), opponents = integer('opponents', 0, 7), port = integer('port', 0, 65535);
  if (!['easy', 'normal', 'hard', 'vera'].includes(args.difficulty)) throw new Error('invalid difficulty');
  const nativeArgs = ['--ra2-dir', args['ra2-dir'], '--map', args.map, '--seed', String(seed), '--opponents', String(opponents), '--difficulty', args.difficulty];
  if (args['max-ticks'] !== undefined) nativeArgs.push('--max-ticks', String(integer('max-ticks', 1, Number.MAX_SAFE_INTEGER)));
  const backend = new NativeBackend(args['play-bin'], nativeArgs);
  const clock = new MatchClock(backend);
  const views = new ViewStream(clock);
  const token = randomBytes(32).toString('hex');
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
    try {
      let size = 0; const chunks = [];
      for await (const chunk of req) {
        size += chunk.length;
        if (size > 60 * 1024) { req.destroy(); return; }
        chunks.push(chunk);
      }
      const request = parseSafeJson(Buffer.concat(chunks).toString('utf8'));
      const result = req.url === '/view' ? await views.poll(request) : await clock.submit(request);
      send(res, 200, result);
    } catch (error) { if (!res.destroyed) send(res, 400, { error: error.message }); }
  });
  server.maxConnections = 16;
  const shutdown = () => { clock.stop(); server.close(); server.closeAllConnections(); };
  process.once('SIGINT', shutdown); process.once('SIGTERM', shutdown);
  try {
    await clock.start({ map: args.map, seed });
    await new Promise((resolve, reject) => { server.once('error', reject); server.listen(port, '127.0.0.1', resolve); });
    console.log(JSON.stringify({ url: `http://127.0.0.1:${server.address().port}`, token, backend: 'native-single-sim', protocol: 'diagnostic-v1' }));
  } catch (error) { shutdown(); throw error; }
}
