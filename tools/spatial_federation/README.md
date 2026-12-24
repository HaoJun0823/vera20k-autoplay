# Spatial Federation: native backend development harness (F1a)

See [roadmap](../../docs/en/spatial-federation/README.md) and [checkpoint](../../docs/en/spatial-federation/CHECKPOINT.md). This is an optional **local diagnostic adapter**, not yet a graphical game client, a regional simulation, or a production server. It uses the actual upstream `vera20k-play` native skirmish CLI; it does not implement any game rules in JS. No existing relay or normal game startup is modified.

The host owns a single native child and advances it autonomously in batches of three ticks, targeting 45 TPS without catch-up bursts. Commands are serialized with ticks in a bounded queue (64 pending, at most 8 per batch); clients cannot issue tick/quit. A queued receipt means native admission, not proof that gameplay took effect. Polling returns the last committed observation, never advances the match. On fault the adapter stops and retains the last known observation. There is no same-match recovery, public deployment or durable command journal. This one-match diagnostic host ends on operator shutdown; after natural finish it retains the final state until shutdown. Startup/fault validation is bounded; the JS adapter rejects unsafe numeric IDs instead of rounding. It is not a replacement for full-width Rust IDs.

## Native run (local Windows example; not yet executed in the delivery environment)

Use the real retail installation; do not distribute game assets. Build from this branch:

```powershell
python -m tools.cargo_run -- build --profile fast -p vera20k-core --bin vera20k-play
$play = python -m tools.cargo_run --resolve vera20k-play --profile fast
node tools/spatial_federation/main.mjs --play-bin $play --ra2-dir G:\YR --map tests/maps/match.map --seed 24301 --opponents 1 --difficulty hard
```

Use a valid two-start map available in your checkout. A successful startup prints a JSON object with a private loopback URL and a random bearer token. In another terminal, copy them locally:

```powershell
$url = 'http://127.0.0.1:REPLACE_PORT'
$headers = @{ Authorization = 'Bearer REPLACE_TOKEN' }
$s = Invoke-RestMethod "$url/state" -Headers $headers
$s.observation | Select-Object tick, state_hash, house, units
# Select the actual MCV from the observation (do not assume an ID).
$mcv = $s.observation.units | Where-Object type_name -eq 'AMCV' | Select-Object -First 1
if ($mcv) {
  $body = @{cmd='order'; order=@{action='deploy'; unit=$mcv.id}} | ConvertTo-Json -Depth 5 -Compress
  Invoke-RestMethod "$url/request" -Method Post -Headers $headers -ContentType 'application/json' -Body $body
}
Invoke-RestMethod "$url/request" -Method Post -Headers $headers -ContentType 'application/json' -Body '{"cmd":"build_options"}'
```

`GET /state` returns `phase` (starting/running/finished/faulted/stopped), optional error or finish reason, and the latest native observation. `POST /request` accepts the native `order`, `build_options`, `placement`, and `cell` requests documented in [play CLI](../../src/play_cli/README.md). The initial schema/map/seed are checked against the worker's ready event, but this is not a map-content digest handshake. This is trusted operator diagnostics only: the underlying contacts projection has known fog/disguise limitations. No CORS, no public bind; keep the token private. A slow or absent client does not gate the simulation, but worker observation serialization is on the critical path; do not use this adapter to measure federation speed or as the final GUI protocol.

## Focused tests

```sh
node --test tools/spatial_federation/backend.test.mjs tools/dedicated_lockstep/match.test.mjs tools/dedicated_lockstep/host.test.mjs
```

The new tests spawn a protocol fixture, not the native binary. They establish process lifecycle, independent ticking, ordering, queue bounds, failure and exact JSON numeric safety only. The next increment must execute with real assets and implement native presentation / command routing; no GUI claim yet.
