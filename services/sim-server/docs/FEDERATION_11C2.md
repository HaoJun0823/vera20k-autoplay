# 11C.2.1 — Live player economy/status projection

Parent 55aa51d14bb2b7096e1125be80618fb72163b6bc (11C.1).
This increment deliberately does NOT implement a second spendable wallet.

## Audit and decision

Native `src/sim/economy.rs` is the single per-House wallet: signed i32
cash, spent statistic, score, Ares storage-backed Available_Money, weed
storage. add_credits uses wrapping arithmetic; spend_money may drain
storage, affects spending statistics, and can take a negative balance.
Ares Available_Money is not necessarily cash. Production scheduler/factory,
bounty, credit_income/refinery, upkeep and triggering paths depend on
the native wallet. A text search for `.economy_mut()` found 53 sim files
(including tests) and `.available_money()` 31 sim files. These counts are
an indication of coupling, not a count of distinct production call sites.

Do not replace those paths with coordinator reads/debits, or add a
global mutex/RPC on each factory/AI decision. Do not sum or mirror
observations into a spendable balance. Region ownership is still
one native House per global player, and a player cannot yet own entities
in other regions. Shared credit transactions would be premature. The
coordinator can own player presence and aggregate views NOW without
replacing native wallet ownership.

## Implemented

- On loading the real region runtime, bind actual native House handles in
  validated local seat order (including AI; excluding neutral/system Houses).
  The handles remain on the owner thread. Coordinator global seat IDs
  use the same order from 11C.1, no string lookup per frame.
- Boot snapshot at frame 0, then a sample every 15 **committed** frames,
  with a final sample on a configured frame limit even when not divisible
  by 15. Approx. 330 ms at nominal 22 ms tick when running in real time.
  Each sample contains signed cash, available money, spent, score and
  defeated flag. Missing House is None; never silently zero its funds.
  Each is stamped with region, local committed frame and native tick.
  No sampling after an uncommitted native end/error. For stopped/ended
  owners not at a sample boundary, their last captured frame may be older
  than the last game frame; this is explicit, not invented data.
- One latest-value slot per owner, try_lock only, immutable Arc payload.
  A slow coordinator read never blocks an owner; skip publication and
  retain newest capture for final result. Only one current vector, no
  accumulating per-frame history. The coordinator keeps a last-known
  cache and rejects a mismatched region, roster, or regressing/conflicting
  stamp. No global simultaneous tick. Joining owners ingests the last
  captured sample even if its latest-slot publication was skipped.
- Trusted operator view joins all 120 seats with current coordinator
  presence and their local region's last wallet/defeat observation.
  my_economy requires a valid attachment and exposes only that player's
  own wallet; stale session refuses. The global operator view includes
  AI and enemy information and must NOT become a remote client API.
- Ordinary non-federated AuthorityHost and 11A/11B bench run pass no
  economy observer; no economic scan on those paths. Live host scans
  O(seats) only on sample frames, never walks entities for economy.
  Periodic capture duration recorded per region (includes reading,
  allocation and nonblocking publication; excludes boot and coordinator
  cost). No actual cost or performance claim without a retail run.

## Proposed later write contract (not implemented)

When a player can own native regional Houses, give each region exclusive
authority over its spendable local cash. A global treasury may own
unallocated funds only, never a copy of local spendable amounts.
For explicit transfers, reserve/debit on sender at its owner commit
boundary, acknowledge exact amount with match/epoch, global player ID,
source region and unique transaction ID; only then credit recipient.
Duplicate requests and receipts must be idempotent. Reject insufficient,
negative, overflow or disappearing House state. Hold in-flight funds in a
durable journal until recipient acknowledgement or proven non-delivery;
never refund on timeout alone. Native spend_money updates statistics and
may drain Ares storage, so a transfer cannot blindly use it; raw
add_credits has wrapping semantics, so bounded validated transfer amounts
need a distinct reviewed native entry seam. Do not write native wallet
balances from coordinator snapshots or allow concurrent credits before
confirmed debit. Restart/replay/save semantics and migration identity are
prerequisites for a durable transaction interface. This is a proposed
protocol, not implemented or validated. For first offline 120-person
battle, native regional economics may be sufficient; prioritize live
viewport, region ownership and measured performance before this feature.

## Single combined smoke (same command as 11C.1)

Apply incremental patch on 11C.1 or cumulative patch on 10B fix, not both.

```powershell
git am vera20k-federation-11c2.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11c2-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

Only one short real-runtime test (60 paced frames by default, smoke
not a performance benchmark). Use actual binary path from cargo_run,
actual CPU IDs. Linux omit .exe. Optional --ticks 300 for more AI activity;
balance may legitimately be unchanged in the 60-frame test. The test
validates the same commands/session checks as 11C.1, plus per-player query
and stale capability, native House row completeness, signed values,
presence, sample counts and per-region stamps. Final tick must match the
control run at its limit. Per-region captures should equal
1 + floor(frames/15) + (frames%15 != 0), i.e. five for 60 frames.
Outputs economy-start.csv, economy-final.csv, economy-regions.csv in
control/, and control-summary.json includes validated timing summary.
The runner checks capture total/max and reports amortized capture ms
per committed frame. It does not claim timing comparison against 11C.1.
Send a single ZIP of the output directory. Old timing benchmark still
uses no economy observer.

## Validation

22 Python tests passed, including 4 new economy CSV validation cases.
Rust tests added for slow reader contention, stale/foreign/conflicting
snapshots, committed-frame-only observer; focused Rust test command
attempted via cargo_run, cargo executable absent. No Rust compilation
or actual retail runtime control/economy test here. No shared funds or
actual debit/credit transfer, no migration, remote auth, persistence,
global trigger executor, or seamless game. No PR/push.
