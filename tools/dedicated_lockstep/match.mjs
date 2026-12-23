// SPDX-License-Identifier: GPL-3.0-only
// A single dedicated match's admission service. The native Rust relay owns
// the clock, command ordering, journal and read-only UDP watch subscriptions.
// No simulation, renderer or command sequencer is implemented here.
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { base64url, relayGrant, watchGrant } from '../spawn/relay_grant.mjs';

const speeds = new Map(JSON.parse(readFileSync(new URL('../../tests/fixtures/lobby/game_contract.json', import.meta.url)))
  .game_speeds.map(({ game_speed, tick_hz }) => [game_speed, tick_hz]));
const MAX_MAP = 16 * 1024 * 1024;
const MAX_BODY = 64 * 1024;
const MAX_EVENTS = 4096;
const MAX_REQUESTS = 4096;
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const token = () => base64url(randomBytes(32));
const nowSeconds = () => Math.floor(Date.now() / 1000);

export function validateSetup({ players, ai, watchers, speed, seed, credits, map }) {
  if (![players, ai, watchers, speed, seed, credits].every(Number.isSafeInteger)
      || players < 1 || ai < 0 || players + ai < 2 || players + ai > 8
      || watchers < 1 || watchers > 16 || !speeds.has(speed)
      || seed < 0 || seed > 0xffffffff || credits < 1000 || credits > 100000
      || !Buffer.isBuffer(map) || !map.length || map.length > MAX_MAP) {
    throw new Error('Invalid match: 1–8 humans, 2–8 total seats, 1–16 watchers, selectable speed, valid seed/credits, and a map <=16 MiB');
  }
}

// This is the existing documented -SPAWN contract, not a second gameplay
// implementation. Every file carries the same source order, seed, map hash,
// AI houses and game speed; only the local view and capability differ.
function spawnIni(setup, source, grant, identity, origin, mapHash) {
  const { players, ai, speed, seed, credits } = setup;
  const name = index => `Player${index + 1}`;
  const side = index => index % 2;
  let text = `[Settings]\nName=${name(source)}\nSide=${side(source)}\nColor=${source}\n`
    + `PlayerCount=${players}\nSourceIndex=${source}\nSeed=${seed}\nGameSpeed=${speed}\n`
    + `Scenario=spawnmap.ini\nExpectedMapDigest=${mapHash}\nSpecialHouseIsAlly=No\nCredits=${credits}\n`
    + (ai ? `AIPlayers=${ai}\n` : '');
  let localIndex = 0;
  for (let index = 0; index < players; index++) {
    if (index === source) continue;
    text += `[Other${++localIndex}]\nName=${name(index)}\nSide=${side(index)}\nColor=${index}\nSourceIndex=${index}\n`;
  }
  if (ai) {
    const rows = Array.from({ length: ai }, (_, index) => players + index);
    text += '[HouseHandicaps]\n' + rows.map(index => `Multi${index + 1}=2\n`).join('')
      + '[HouseCountries]\n' + rows.map(index => `Multi${index + 1}=${side(index)}\n`).join('')
      + '[HouseColors]\n' + rows.map(index => `Multi${index + 1}=${index}\n`).join('');
  }
  return text + `[Relay]\nAddress=${grant.address}\nMatchId=${identity.matchId}\nPlayerId=${identity.id}\n`
    + `Ticket=${grant.ticket}\nPacketKey=${grant.packet_key}\nPayloadKey=${grant.payload_key}\n`
    + `OrderingCertificate=${grant.ordering_certificate}\nServiceUrl=${origin}\nToken=${identity.token}\nAdmissionTimeout=180\n`;
}

function cursor(value) {
  const n = typeof value === 'string' && /^\d+$/.test(value) ? Number(value) : value;
  if (!Number.isSafeInteger(n) || n < 0 || n >= Number.MAX_SAFE_INTEGER) throw new Error('invalid cursor');
  return n;
}

async function readBody(req) {
  const chunks = [];
  let length = 0;
  for await (const chunk of req) {
    length += chunk.length;
    if (length > MAX_BODY) throw new Error('request too large');
    chunks.push(chunk);
  }
  const value = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('invalid command');
  return value;
}

export function createMatch(setup, { key, relayAddress, origin, now = nowSeconds }) {
  validateSetup(setup);
  // Make the match immutable, including the authored map supplied by the owner.
  setup = { ...setup, map: Buffer.from(setup.map) };
  const matchId = randomUUID();
  const payloadKey = token();
  const mapHash = sha256(setup.map);
  const created = now();
  const ordering = {
    sources_mask: 2 ** setup.players - 1,
    tick_hz: speeds.get(setup.speed),
    // The relay advances at the nominated rate. Do not globally slow down
    // merely because a receiver is behind. Solo versus AI still uses relay.
    pacing: 'off', alone: setup.players === 1,
  };
  const people = Array.from({ length: setup.players }, (_, source) => ({
    role: 'player', source, id: randomUUID(), matchId, token: token(),
    ready: false, pings: null, finished: false, events: [], requests: new Map(),
  }));
  const observers = Array.from({ length: setup.watchers }, (_, index) => ({
    role: 'watch', index, id: randomUUID(), matchId, token: token(),
  }));
  const principals = new Map([...people, ...observers].map(p => [p.token, p]));
  // Freeze ONE shared certificate, including its original expiration, not a
  // different certificate every ticket renewal. Individual tickets expire.
  const certificate = relayGrant(key, relayAddress, matchId, 0, created,
    people[0].id, 1, payloadKey, 300, ordering).ordering_certificate;
  const playerGrant = p => ({
    ...relayGrant(key, relayAddress, matchId, p.source, now(), p.id, 1, payloadKey, 300, ordering),
    ordering_certificate: certificate,
  });
  const observerGrant = p => watchGrant(key, relayAddress, matchId, now(), p.id, payloadKey, 300, certificate);
  const ended = () => people.every(p => p.finished);
  const alive = () => now() < created + 86400;
  const emit = (p, kind, payload) => {
    if (p.events.length >= MAX_EVENTS) throw new Error('match event capacity exhausted');
    p.events.push({ sequence: p.events.length + 1, kind, payload });
  };
  const batch = (p, after) => {
    const events = p.events.slice(Math.min(after, p.events.length), after + 128);
    return { events, cursor: events.at(-1)?.sequence ?? Math.min(after, p.events.length) };
  };
  let startConfirmed = false;
  let timingConfirmed = false;
  function validPings(value) {
    return Array.isArray(value) && value.length <= people.length
      && new Set(value.map(item => item?.source_index)).size === value.length
      && value.every(item => item && Number.isSafeInteger(item.source_index)
        && item.source_index >= 0 && item.source_index < people.length
        && Number.isSafeInteger(item.round_trip_ms) && item.round_trip_ms >= 0
        && item.round_trip_ms <= 0xffffffff);
  }
  function command(p, value) {
    const { operation, payload = {}, request_id } = value;
    const after = cursor(value.after ?? 0);
    if (after > p.events.length) return [400, { code: 'invalid_cursor' }];
    if (typeof request_id !== 'string' || !request_id || request_id.length > 128
        || !payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return [400, { code: 'invalid_command' }];
    }
    if (operation !== 'leave' && payload.match_id !== matchId) return [409, { code: 'unknown_match' }];
    const fingerprint = JSON.stringify([operation, payload]);
    const prior = p.requests.get(request_id);
    if (prior !== undefined) {
      return prior === fingerprint ? [200, batch(p, after)] : [409, { code: 'request_conflict' }];
    }
    if (p.requests.size >= MAX_REQUESTS) return [429, { code: 'request_limit' }];
    if (p.finished && !['finish', 'leave'].includes(operation)) return [409, { code: 'unknown_match' }];
    switch (operation) {
      case 'relay_ready':
        p.ready = true;
        if (!startConfirmed && people.every(other => other.ready)) {
          startConfirmed = true;
          for (const other of people) emit(other, 'start_confirmed', { match_id: matchId });
        }
        break;
      case 'latency_ready':
        if (!p.ready || !startConfirmed || !validPings(payload.pings)) return [400, { code: 'invalid_pings' }];
        if (!timingConfirmed) p.pings = payload.pings;
        if (!timingConfirmed && people.every(other => other.pings !== null)) {
          timingConfirmed = true;
          const pings = people.map(() => 0);
          for (const other of people) for (const peer of other.pings)
            pings[peer.source_index] = Math.max(pings[peer.source_index], peer.round_trip_ms);
          for (const other of people) emit(other, 'timing_confirmed', { match_id: matchId, pings, relay: playerGrant(other) });
        }
        break;
      case 'renew_relay':
        emit(p, 'relay_renewed', { match_id: matchId, relay: playerGrant(p) });
        break;
      case 'finish':
      case 'leave':
        p.finished = true;
        break;
      default:
        return [400, { code: 'unknown_operation' }];
    }
    p.requests.set(request_id, fingerprint);
    return [200, batch(p, after)];
  }

  const server = createServer({ requestTimeout: 10000, headersTimeout: 5000 }, async (req, res) => {
    const json = (status, value) => {
      res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' });
      res.end(JSON.stringify(status >= 400 && value.code ? { error: { code: value.code, message: value.code } } : value));
    };
    try {
      const p = principals.get(/^Bearer ([A-Za-z0-9_-]+)$/.exec(req.headers.authorization ?? '')?.[1]);
      if (!p) return json(401, { code: 'unauthorized' });
      if (!alive()) return json(409, { code: 'unknown_match' });
      const url = new URL(req.url, 'http://localhost');
      if (req.method === 'GET' && url.pathname === '/v1/dedicated/launch') {
        // A join file is issued fresh, so it can be used hours after hosting.
        // There is deliberately no player takeover in this prototype.
        if (ended() || (p.role === 'player' && (p.ready || p.finished)))
          return json(409, { code: 'already_started_or_finished' });
        const grant = p.role === 'watch' ? observerGrant(p) : playerGrant(p);
        return json(200, { match_id: matchId, role: p.role, map_sha256: mapHash,
          spawn_ini: spawnIni(setup, p.role === 'watch' ? 0 : p.source, grant, p, origin, mapHash) });
      }
      if (req.method === 'GET' && url.pathname === '/v1/dedicated/map') {
        res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': setup.map.length, 'cache-control': 'no-store' });
        return res.end(setup.map);
      }
      if (p.role === 'watch') {
        if (req.method !== 'GET' || url.pathname !== '/v1/events') return json(403, { code: 'forbidden' });
        if (ended()) return json(409, { code: 'unknown_match' });
        const sequence = cursor(url.searchParams.get('after') ?? '0') + 1;
        return json(200, { cursor: sequence, events: [{ sequence, kind: 'watch_renewed',
          payload: { match_id: matchId, relay: observerGrant(p) } }] });
      }
      if (req.method === 'GET' && url.pathname === '/v1/events') {
        const after = cursor(url.searchParams.get('after') ?? '0');
        if (after > p.events.length) return json(400, { code: 'invalid_cursor' });
        return json(200, batch(p, after));
      }
      if (req.method === 'GET' && url.pathname === '/v1/match/resume') {
        if (p.finished) return json(409, { code: 'unknown_match' });
        return json(200, { match_id: matchId, cursor: p.events.length, relay: playerGrant(p) });
      }
      if (req.method === 'POST' && url.pathname === '/v1/commands') {
        const [status, response] = command(p, await readBody(req));
        return json(status, response);
      }
      return json(404, { code: 'not_found' });
    } catch {
      if (!res.headersSent && !res.destroyed) json(400, { code: 'invalid_request' });
      else res.destroy();
    }
  });
  const invites = [...people, ...observers].map(p => ({
    filename: p.role === 'watch' ? `watch-${p.index + 1}.json` : `player-${p.source + 1}.json`,
    value: { role: p.role, match_id: matchId, origin, token: p.token },
  }));
  return { server, invites, matchId, mapHash };
}
