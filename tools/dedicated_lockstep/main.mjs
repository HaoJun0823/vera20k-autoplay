// SPDX-License-Identifier: GPL-3.0-only
// Dedicated lockstep starter for the native -SPAWN client and Rust relay.
// It owns admission/configuration, not game rules or frame scheduling.
import { createHash, randomBytes } from 'node:crypto';
import { createWriteStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { isIPv4 } from 'node:net';
import { resolve, join } from 'node:path';
import { parseArgs } from 'node:util';
import { createMatch, validateSetup } from './match.mjs';

const MAX_MAP = 16 * 1024 * 1024;
const writePrivate = (file, data) => writeFileSync(file, data, { flag: 'wx', mode: 0o600 });
const checkedFile = file => {
  const path = resolve(file);
  if (!statSync(path).isFile()) throw new Error('Expected a regular file');
  return path;
};
const required = (values, name) => {
  if (!values[name]) throw new Error(`Missing --${name}`);
  return values[name];
};
const integer = (name, value) => {
  const number = Number(value);
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(number)) throw new Error(`Invalid --${name}`);
  return number;
};
function address(value, { bind = false } = {}) {
  const [ip, port, extra] = value.split(':');
  const number = Number(port);
  if (extra !== undefined || !isIPv4(ip) || !/^\d+$/.test(port ?? '')
      || number < 1 || number > 65535 || (!bind && (ip === '0.0.0.0' || ip === '255.255.255.255' || Number(ip.split('.')[0]) >= 224))) {
    throw new Error('Expected an IPv4 address and nonzero port');
  }
  return { ip, port: number, text: `${ip}:${number}` };
}
function validatedOrigin(value) {
  const url = new URL(value);
  if (url.username || url.password || url.pathname !== '/' || url.search || url.hash
      || !(url.protocol === 'https:' || (url.protocol === 'http:' && url.hostname === '127.0.0.1'))) {
    throw new Error('Origin must be HTTPS, or HTTP to 127.0.0.1 for local use');
  }
  return url.origin;
}
function newDir(path) {
  // Fail closed rather than overwriting a previous match or player profile.
  mkdirSync(path, { mode: 0o700 });
}
const format = {
  state: { type: 'string' }, 'relay-bin': { type: 'string' }, map: { type: 'string' },
  players: { type: 'string', default: '1' }, ai: { type: 'string', default: '1' },
  watchers: { type: 'string', default: '1' }, speed: { type: 'string', default: '2' },
  seed: { type: 'string', default: '4242' }, credits: { type: 'string', default: '10000' },
  listen: { type: 'string', default: '127.0.0.1:8787' },
  'relay-bind': { type: 'string', default: '127.0.0.1:5000' },
  'relay-address': { type: 'string' }, origin: { type: 'string' },
};

async function serve(argv) {
  const { values: v } = parseArgs({ args: argv, options: format });
  const state = resolve(required(v, 'state'));
  const executable = checkedFile(required(v, 'relay-bin'));
  const map = checkedFile(required(v, 'map'));
  if (statSync(map).size > MAX_MAP) throw new Error('Map exceeds 16 MiB');
  const setup = { map: readFileSync(map) };
  for (const name of ['players', 'ai', 'watchers', 'speed', 'seed', 'credits'])
    setup[name] = integer(name, v[name]);
  validateSetup(setup);
  const listen = address(v.listen, { bind: true });
  if (listen.ip !== '127.0.0.1') throw new Error('Admission HTTP must remain on loopback; use a trusted HTTPS reverse proxy for other machines');
  const relayBind = address(v['relay-bind'], { bind: true });
  const relayAddress = address(v['relay-address'] ?? relayBind.text).text;
  const origin = validatedOrigin(v.origin ?? `http://${listen.text}`);
  newDir(state);
  const journal = join(state, 'relay-journal');
  mkdirSync(journal, { mode: 0o700 });
  const key = randomBytes(32).toString('hex');
  const credential = join(state, 'relay-ticket-key');
  writePrivate(credential, key + '\n');
  const match = createMatch(setup, { key, relayAddress, origin });
  // Bind the match service first. It issues no invitations until a native
  // relay has actually bound its UDP socket and opened its journal.
  match.server.listen(listen.port, listen.ip);
  await once(match.server, 'listening');
  const env = { ...process.env, VERA_RELAY_BIND: relayBind.text,
    VERA_RELAY_STATE_DIR: journal, VERA_RELAY_TICKET_KEY_FILE: credential };
  delete env.STATE_DIRECTORY;
  delete env.CREDENTIALS_DIRECTORY;
  delete env.VERA_RELAY_TICKET_KEY;
  // The matchmaking service is deliberately not an online federation node.
  for (const k of Object.keys(env)) if (k.startsWith('VERA_RELAY_OUTCOME') || k.startsWith('VERA_RELAY_FEDERATION')) delete env[k];
  const log = createWriteStream(join(state, 'relay.log'), { flags: 'wx', mode: 0o600 });
  const child = spawn(executable, [], { env, cwd: state, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  child.stdout.pipe(log, { end: false });
  child.stderr.pipe(log, { end: false });
  let closed = false;
  const shutdown = (code = 0) => {
    if (closed) return;
    closed = true;
    match.server.close();
    match.server.closeAllConnections();
    if (child.exitCode === null && child.signalCode === null) child.kill();
    process.exitCode = code;
  };
  child.once('error', () => { console.error('Could not start the native relay'); shutdown(1); });
  child.once('close', (code, signal) => {
    log.end();
    if (!closed) {
      console.error(`Native relay stopped (${code ?? signal}); see relay.log`);
      shutdown(1);
    }
  });
  process.once('SIGINT', () => shutdown());
  process.once('SIGTERM', () => shutdown());
  // Await the actual Rust relay readiness message, not just the process PID.
  let line = '';
  let ready = false;
  const timeout = setTimeout(() => {
    console.error('Native relay did not become ready; see relay.log');
    shutdown(1);
  }, 15000);
  child.stderr.on('data', chunk => {
    if (closed || ready) return;
    line = (line + chunk.toString()).slice(-4096);
    if (!line.includes('VERA20k relay listening on ')) return;
    ready = true;
    clearTimeout(timeout);
    try {
      for (const invite of match.invites)
        writePrivate(join(state, invite.filename), JSON.stringify(invite.value, null, 2) + '\n');
      writePrivate(join(state, 'match.json'), JSON.stringify({
        match_id: match.matchId, map_sha256: match.mapHash,
        players: setup.players, ai: setup.ai, watchers: setup.watchers, speed: setup.speed,
        relay_address: relayAddress, service_origin: origin,
      }, null, 2) + '\n');
      console.log(`Dedicated lockstep ready: ${match.matchId}\nUDP relay: ${relayAddress}\nMatch API: ${origin}\nInvitations: ${state}`);
      console.log('Launch each player with play; join the independent spectator with watch. Ctrl+C stops the server.');
    } catch {
      console.error('Could not write invitation files');
      shutdown(1);
    }
  });
  child.once('close', () => clearTimeout(timeout));
}

async function fetchBounded(origin, path, invite, cap) {
  const response = await fetch(new URL(path, origin), {
    headers: { Authorization: `Bearer ${invite.token}` },
    redirect: 'error', signal: AbortSignal.timeout(30000),
  });
  if (!response.ok) throw new Error(`Server refused ${path} (HTTP ${response.status})`);
  const chunks = [];
  let size = 0;
  for await (const chunk of response.body) {
    size += chunk.length;
    if (size > cap) throw new Error('Response exceeds size limit');
    chunks.push(Buffer.from(chunk));
  }
  return Buffer.concat(chunks);
}

async function connect(role, argv) {
  const { values: v } = parseArgs({ args: argv, options: {
    invite: { type: 'string' }, profile: { type: 'string' },
    'game-bin': { type: 'string' }, ra2: { type: 'string' },
    'prepare-only': { type: 'boolean', default: false },
  } });
  const invitationFile = checkedFile(required(v, 'invite'));
  if (statSync(invitationFile).size > 4096) throw new Error('Invalid invitation size');
  const invite = JSON.parse(readFileSync(invitationFile));
  if (invite.role !== role || !/^[A-Za-z0-9_-]{43}$/.test(invite.token ?? '')
      || !/^[0-9a-f-]{36}$/i.test(invite.match_id ?? '')) throw new Error('Wrong or invalid invitation');
  const origin = validatedOrigin(invite.origin);
  const profile = resolve(required(v, 'profile'));
  if (existsSync(profile)) throw new Error('Choose a new profile directory');
  const retail = resolve(required(v, 'ra2'));
  if (!statSync(retail).isDirectory() || /[\r\n"]/u.test(retail)) throw new Error('Invalid local retail directory');
  const executable = v['prepare-only'] ? null : checkedFile(required(v, 'game-bin'));
  const launch = JSON.parse(await fetchBounded(origin, '/v1/dedicated/launch', invite, 64 * 1024));
  if (launch.match_id !== invite.match_id || launch.role !== role
      || !/^[0-9a-f]{64}$/.test(launch.map_sha256 ?? '') || typeof launch.spawn_ini !== 'string') throw new Error('Invalid launch identity');
  const map = await fetchBounded(origin, '/v1/dedicated/map', invite, MAX_MAP);
  if (createHash('sha256').update(map).digest('hex') !== launch.map_sha256) throw new Error('Map digest differs');
  newDir(profile);
  writePrivate(join(profile, 'spawn.ini'), launch.spawn_ini);
  writePrivate(join(profile, 'spawnmap.ini'), map);
  writePrivate(join(profile, 'VERA.INI'), `[Paths]\nGameDir="${retail}"\n[Video]\nScreenWidth=1280\nScreenHeight=720\n`);
  console.log(`Prepared ${role} profile: ${profile}`);
  if (v['prepare-only']) return;
  // Use the actual normal client and renderer, not the old D3/D4 viewer.
  // Test/benchmark environment switches must not leak into real gameplay.
  const env = { ...process.env };
  for (const name of Object.keys(env)) if (name.startsWith('VERA20K_SPAWN_')) delete env[name];
  delete env.RA2_QUICKPLAY;
  env.VERA20K_SETTINGS_DIR = profile;
  env.VERA20K_GAME_DIR = retail;
  const child = spawn(executable, ['-SPAWN', '-WIN'], { cwd: profile, env, stdio: 'inherit' });
  try {
    const [code] = await once(child, 'exit');
    process.exitCode = code ?? 1;
  } catch {
    throw new Error('Native game launch failed');
  }
}

function usage() {
  console.log(`Usage:
  node tools/dedicated_lockstep/main.mjs serve --state NEW_DIR --relay-bin FILE --map FILE [--players 1 --ai 1 --watchers 1]
  node tools/dedicated_lockstep/main.mjs play --invite player-1.json --profile NEW_DIR --ra2 RETAIL --game-bin FILE
  node tools/dedicated_lockstep/main.mjs watch --invite watch-1.json --profile NEW_DIR --ra2 RETAIL --game-bin FILE
  Serve options: --listen 127.0.0.1:8787 --relay-bind 127.0.0.1:5000 --relay-address IPv4:port --origin https://HOST
  Launch options: --prepare-only (write profile only).
  For LAN/Internet use a trusted HTTPS reverse proxy for the match API; keep the API bound to loopback.`);
}

try {
  const [action, ...argv] = process.argv.slice(2);
  if (action === 'serve') await serve(argv);
  else if (action === 'play') await connect('player', argv);
  else if (action === 'watch') await connect('watch', argv);
  else if (action === '--help' || action === 'help' || !action) usage();
  else { usage(); process.exitCode = 2; }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
