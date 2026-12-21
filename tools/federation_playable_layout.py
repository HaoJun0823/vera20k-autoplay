"""Validate the original flat native-client map against the server's exact split.

11P must call this before starting either process. The server handshake binds
the actual parsed map and rules hashes; this offline validator additionally
proves that the source is the map from which the regional maps were cut.
"""
import argparse
import json
from pathlib import Path

from tools.federation_bench import compiled_layout
from tools.federation_split import digest, read_map, split, split_padded


def validate(source: Path, layout: Path, *, allow_padded=False):
    manifest, maps, seats = compiled_layout(layout,allow_padded=allow_padded)
    if digest(source) != manifest["source_sha256"]:
        raise ValueError("source hash mismatch")
    scene = read_map(source)
    axis = int(manifest["grid"].split("x")[0])
    if manifest["grid"] != f"{axis}x{axis}":
        raise ValueError("native global presentation requires square grid")
    padding=manifest.get("padding",0)
    if padding and not allow_padded:
        raise ValueError("padded layouts are headless benchmark-only")
    regions, routes, terrain = split_padded(scene,axis,padding) if padding else split(scene, axis)
    if (scene.size != manifest["source_size"]
            or scene.size // axis != manifest["tile_size"]
            or routes != manifest["start_routes"]
            or terrain != manifest["terrain"]
            or len(maps) != len(regions)
            or len(scene.starts) != manifest["source_starts"]
            or len(scene.ore) != manifest["source_ore"]
            or len(scene.trees) != manifest["source_trees"]):
        raise ValueError("source layout metadata mismatch")
    if len(scene.starts) > 120 or len(scene.starts) != seats * len(regions):
        raise ValueError("unsupported total seat count")
    for i, (path, expected) in enumerate(zip(maps, regions)):
        if read_map(path,expected.local_size) != expected:
            raise ValueError(f"region {i} differs from exact source split")
    return dict(source_map=str(source.resolve()), source_sha256=manifest["source_sha256"],
                grid=manifest["grid"], size=scene.size, seats=len(scene.starts), padding=padding,
                region_maps=[str(p.resolve()) for p in maps],
                world_map_env="VERA20K_FEDERATION_PLAY_WORLD_MAP")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-map", required=True, type=Path)
    parser.add_argument("--layout", required=True, type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(validate(args.source_map, args.layout), indent=2))
    except (ValueError, OSError, KeyError, TypeError) as exc:
        parser.exit(1, f"playable layout: {exc}\n")


if __name__ == "__main__":
    main()
