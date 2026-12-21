"""11P bounded loopback smoke client. This tests transport/authority ingress,
not GPU rendering or the actual effects of a gameplay command."""
import json
import socket
import struct
import time

VERSION = 2
MAX_PACKET = 4 * 1024 * 1024


def read_exact(stream, count):
    result = bytearray()
    while len(result) < count:
        chunk = stream.recv(count - len(result))
        if not chunk:
            raise ValueError("server closed during a framed packet")
        result.extend(chunk)
    return bytes(result)


def receive(stream):
    size, = struct.unpack("<I", read_exact(stream, 4))
    if not 0 < size <= MAX_PACKET:
        raise ValueError("invalid packet size")
    return json.loads(read_exact(stream, size))


def send(stream, payload):
    data = json.dumps(payload, separators=(",", ":")).encode("utf-8")
    if not 0 < len(data) <= MAX_PACKET:
        raise ValueError("packet size cap")
    stream.sendall(struct.pack("<I", len(data)) + data)


def key(identity):
    return identity["session"], identity["origin"], identity["serial"]


def interest(ready, u=None, v=None):
    size = ready["tile_size"] * 2
    w, h = ready["cols"] * size, ready["rows"] * size
    u = ready["focus_u"] if u is None else u
    v = ready["focus_v"] if v is None else v
    return dict(u=max(0, min(w - 64, u - 32)), v=max(0, min(h - 64, v - 32)), width=64, height=64)


def validate_manifest(ready, manifest):
    for name in ("version", "session", "cols", "rows", "tile_size"):
        if ready[name] != manifest[name]:
            raise ValueError(f"hello {name} mismatch")
    if manifest["world_content"] != [ready["map_hash"], ready["rules_hash"]]:
        raise ValueError("hello source/rules mismatch")
    if manifest["home_focus"] != {"u": ready["focus_u"], "v": ready["focus_v"]}:
        raise ValueError("hello home focus mismatch")
    if (len(manifest["content"]) != ready["cols"] * ready["rows"]
            or any(pair[1] != ready["rules_hash"] for pair in manifest["content"])):
        raise ValueError("hello regional manifest mismatch")


class Probe:
    def __init__(self, stream, ready, token):
        self.stream = stream
        self.ready = ready
        self.stamp = None
        self.rect = None
        self.actors = {}
        self.player = None
        self.production = {}
        self.fog = []
        self.committed = 0
        self.sequence = 0
        self.receipts = {}
        self.delta_count = 0
        self.keyframes = 0
        self.orders = []
        send(stream, {"Hello": {"version": VERSION, "token": token,
                                "bootstrap_content": [ready["map_hash"], ready["rules_hash"]]}})
        response = receive(stream)
        if not isinstance(response, dict) or "Hello" not in response:
            raise ValueError("server hello rejected")
        validate_manifest(ready, response["Hello"])

    def poll(self, rect, commands=(), reset=False):
        requests = []
        for command in commands:
            self.sequence += 1
            requests.append({"request": self.sequence, "command": command})
        baseline = None if reset else self.stamp
        send(self.stream, {"Poll": {"rect": rect, "baseline": baseline, "commands": requests}})
        response = receive(self.stream)
        if not isinstance(response, dict) or "Poll" not in response:
            raise ValueError("unexpected response")
        payload = response["Poll"]
        committed = payload["committed"]
        if committed < self.committed:
            raise ValueError("global frame reverted")
        self.committed = committed
        if [a["request"] for a in payload["admissions"]] != [o["request"] for o in requests]:
            raise ValueError("admission sequence mismatch")
        for order, a in zip(requests, payload["admissions"]):
            if a["sequence"] is None or a["frame"] is None:
                raise ValueError(f"smoke command refused at coordinator: {next(iter(order['command']))}")
            self.orders.append({"command": next(iter(order["command"])),
                                "sequence": a["sequence"], "frame": a["frame"]})
        for receipt in payload["receipts"]:
            if receipt["frame"] > committed:
                raise ValueError("uncommitted receipt")
            self.receipts[receipt["sequence"]] = receipt
        p = payload["patch"]
        if p is not None:
            stamp = p["stamp"]
            if stamp["frame"] > committed or p["rect"] != rect or p["player"]["frame"] != stamp["frame"]:
                raise ValueError("uncommitted or wrong-interest picture")
            if self.stamp and (stamp["frame"] < self.stamp["frame"] or
                               stamp["generation"] < self.stamp["generation"]):
                raise ValueError("picture reverted")
            if p["baseline"] is None:
                if p["remove"]:
                    raise ValueError("keyframe with removals")
                self.actors = {}
                self.keyframes += 1
            elif p["baseline"] == baseline == self.stamp and rect == self.rect:
                self.delta_count += 1
                for identity in p["remove"]:
                    del self.actors[key(identity)]
            else:
                raise ValueError("invalid delta baseline")
            for actor in p["upsert"]:
                if actor["id"]["session"] != self.ready["session"]:
                    raise ValueError("foreign session actor")
                self.actors[key(actor["id"])] = actor
            if len(self.actors) > 2048:
                raise ValueError("replica actor cap")
            self.stamp, self.rect = stamp, rect
            self.player, self.production, self.fog = p["player"], p["production"], p["fog"]
        return p

    def until(self, rect, predicate, deadline):
        while time.monotonic() < deadline:
            self.poll(rect)
            if predicate():
                return
            time.sleep(.08)
        raise TimeoutError("timed out waiting for committed smoke evidence")

    def wait_orders(self, rect, commands, deadline):
        start = len(self.orders)
        self.poll(rect, commands)
        orders = self.orders[start:]
        self.until(rect, lambda: all(o["sequence"] in self.receipts for o in orders), deadline)
        for order in orders:
            receipt = self.receipts[order["sequence"]]
            if not receipt["admitted"] or receipt["frame"] < order["frame"]:
                raise ValueError(f"native order refused: {order['command']}")
            order["receipt_frame"] = receipt["frame"]


def run_smoke(ready, token, timeout):
    deadline = time.monotonic() + timeout
    rect = interest(ready)
    with socket.create_connection((ready["host"], ready["port"]), timeout=3) as stream:
        stream.settimeout(3)
        probe = Probe(stream, ready, token)
        probe.poll(rect)
        if probe.committed != 0:
            raise ValueError("server ticked before first interest")
        probe.until(rect, lambda: probe.stamp is not None and
                    any(a["player"] == 0 for a in probe.actors.values()), deadline)
        first = probe.stamp.copy()
        own = next(a for a in probe.actors.values() if a["player"] == 0)
        actor = {"actor": own["id"], "epoch": own["epoch"]}
        c = own["cell"]
        pitch = ready["tile_size"] * 2
        # Pick an observed nearby cell in the same tile (native movement still
        # decides actual pathing/arrival). Self cell is a last-resort legal target.
        visible = [f["cell"] for f in probe.fog if f["visible"]
                   and f["cell"]["u"] // pitch == c["u"] // pitch
                   and f["cell"]["v"] // pitch == c["v"] // pitch
                   and f["cell"] != c]
        target = min(visible, key=lambda f: abs(f["u"]-c["u"])+abs(f["v"]-c["v"]), default=c)
        probe.wait_orders(rect, [{"Stop": actor}, {"Move": {**actor, "target": target}}], deadline)
        # Try the native production chain when initial build options allow it.
        # Deploy may itself fail at the gameplay layer despite native ingress
        # receipt, so record missing actual options rather than invent success.
        mcv = next((a for a in probe.actors.values() if a["player"] == 0
                    and a["type_name"].upper() in ("AMCV", "SMCV", "PCV")), None)
        if not probe.production.get("options") and mcv:
            probe.wait_orders(rect, [{"Deploy": {"actor": mcv["id"], "epoch": mcv["epoch"]}}], deadline)
            try:
                probe.until(rect, lambda: any(o["enabled"] for o in probe.production.get("options", [])),
                            min(deadline, time.monotonic()+20))
            except TimeoutError:
                pass
        option = next((o for o in probe.production.get("options", []) if o["enabled"] and not o["limited"]), None)
        if option:
            probe.wait_orders(rect, [{"QueueProduction": {"type_name": option["name"]}}], deadline)
        enemy = next((a for a in probe.actors.values() if a["player"] not in (None, 0)), None)
        own = next((a for a in probe.actors.values() if a["player"] == 0), None)
        if enemy and own:
            probe.wait_orders(rect, [{"Attack": {"actor": own["id"], "epoch": own["epoch"],
                             "target": enemy["id"], "target_epoch": enemy["epoch"]}}], deadline)
        probe.until(rect, lambda: probe.delta_count > 0, deadline)
        old_generation = probe.stamp["generation"]
        # Deliberate lost baseline; full re-admission, not gameplay death.
        p = probe.poll(rect, reset=True)
        if p is None or p["baseline"] is not None:
            raise ValueError("lost-baseline full view absent")
        seam = interest(ready, pitch, ready["focus_v"])
        if seam == rect:
            seam = interest(ready, ready["focus_u"], pitch)
        if not seam["u"] < pitch < seam["u"]+seam["width"] and not seam["v"] < pitch < seam["v"]+seam["height"]:
            raise ValueError("smoke seam rectangle does not span tiles")
        probe.until(seam, lambda: probe.rect == seam and probe.stamp["generation"] > old_generation, deadline)
        previous = probe.committed
        # Hold the reader below the socket idle timeout; a late client must
        # not govern the server frame clock.
        time.sleep(1.2)
        probe.poll(seam)
        if probe.committed <= previous:
            raise ValueError("server did not advance during an idle reader interval")
        return dict(first_frame=first["frame"], final_observed_frame=probe.committed,
                    keyframes=probe.keyframes, deltas=probe.delta_count, seam_interest=seam,
                    slow_reader_advanced=True, orders=probe.orders,
                    production_receipt=option is not None, attack_receipt=enemy is not None and own is not None,
                    scope="native authority wire ingress, not actual gameplay effects or GUI proof")
