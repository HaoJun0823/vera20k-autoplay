// Protocol fixture only: no native simulation or gameplay evidence.
import { createInterface } from 'node:readline';
const args = process.argv.slice(2);
const opt = (name, fallback) => args.includes(name) ? args[args.indexOf(name) + 1] : fallback;
let tick = 0;
const mode = opt('--mode', 'normal');
const limit = Number(opt('--max-ticks', '10000'));
const obs = () => ({ tick, binary_frame: tick, state_hash: tick.toString(16).padStart(16, '0'), units: [], contacts: [], factories: [] });
const emit = event => console.log(JSON.stringify(event));
if (mode === 'hang') setInterval(() => {}, 1000);
else {
  emit({ event: 'ready', schema: 'vera20k.play.v1', map: opt('--map', 'test.map'), seed: Number(opt('--seed', '0')), observation: obs() });
  for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
    const req = JSON.parse(line);
    if (req.cmd === 'tick') {
      if (mode === 'crash') process.exit(7);
      tick = Math.min(limit, tick + req.ticks + (mode === 'wrong-tick' ? 1 : 0));
      if (tick === limit) { emit({ event: 'finished', reason: 'tick_limit', observation: obs() }); break; }
      emit({ event: 'state', observation: obs() });
    } else if (req.cmd === 'order') {
      if (req.order?.action === 'reject') emit({ event: 'error', fatal: false, message: 'fixture refusal' });
      else emit({ event: 'queued', tick });
    } else if (req.cmd === 'view') {
      emit({ event: 'view', view: { schema: 'vera20k.spatial.view.v1', tick: tick + (mode === 'wrong-view' ? 1 : 0), binary_frame: tick, map_width: 512, map_height: 512, map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16), rect: req.rect, house: {}, factories: [], build_options: [], actors: [], cells: [] } });
    } else if (req.cmd === 'build_options') emit({ event: 'build_options', options: [] });
    else emit({ event: 'error', fatal: false, message: 'fixture unsupported' });
  }
}
