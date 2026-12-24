// SPDX-License-Identifier: GPL-3.0-only
// Real HTTP + child process contract; the child is a fixture, NOT game logic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';
import { NativeBackend, MatchClock } from './backend.mjs';
import { createGateway } from './gateway.mjs';

const fixture = fileURLToPath(new URL('./test/fixture-worker.mjs', import.meta.url));
test('loopback HTTP admission and subsequent committed deployment view are distinct', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'deploy-view'], { timeoutMs: 3000 });
  const match = new MatchClock(backend, { intervalMs: 20 });
  const { server, token } = createGateway(match);
  t.after(() => { match.stop(); server.close(); server.closeAllConnections(); });
  await match.start();
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
  const url = `http://127.0.0.1:${server.address().port}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const rect = { x: 0, y: 0, width: 4, height: 4 };
  const post = async (path, body) => {
    const res = await fetch(url + path, { method: 'POST', headers, body: JSON.stringify(body) });
    assert.equal(res.status, 200); return res.json();
  };
  assert.equal((await fetch(url + '/state')).status, 401);
  const first = await post('/view', { rect, baseline: null });
  assert.equal(first.actors.upsert[0].type_name, 'AMCV');
  const id = first.actors.upsert[0].id;
  assert.equal(id, '18446744073709551615');
  const refused = await post('/request', { cmd: 'order', order: { action: 'deploy', unit: '18446744073709551614' } });
  assert.equal(refused.event, 'error'); assert.equal(refused.fatal, false);
  const queued = await post('/request', { cmd: 'order', order: { action: 'deploy', unit: id } });
  assert.equal(queued.event, 'queued'); assert.equal(queued.sequence, 1);
  let baseline = first.revision, result;
  for (let i = 0; i < 20; i++) {
    const next = await post('/view', { rect, baseline });
    assert.equal(next.baseline, baseline); baseline = next.revision;
    if (next.actors.upsert.some(a => a.type_name === 'GACNST')) { result = next; break; }
    await sleep(10);
  }
  assert.ok(result, 'fixture deploy must appear in a later picture');
  assert.ok(result.tick > queued.tick); assert.deepEqual(result.actors.remove, [id]);
  assert.equal(result.actors.upsert[0].id, '9007199254740993');
  assert.equal(result.build_options[0].type_name, 'GAPOWR');
  // Simulate a lost response: the server must send a fresh view rather than
  // a delta against a baseline the receiver never acknowledged.
  await post('/view', { rect, baseline });
  const reset = await post('/view', { rect, baseline });
  assert.equal(reset.baseline, null); assert.equal(reset.actors.upsert[0].type_name, 'GACNST');
});
