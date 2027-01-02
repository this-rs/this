"""Verify the resolved Rust packages in either isolated consumer workspace."""
import argparse
import json
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("--transfer", action="store_true")
args = parser.parse_args()
root = Path(__file__).resolve().parents[2]
paths = {
    "this-inert-generator": "crates/this-inert-generator",
    "this-descriptor": "crates/this-descriptor",
    "this-physics": "experiments/physics",
}
if args.transfer:
    paths.update({
        "this-brain": "crates/this-brain",
        "this-fractal-transfer": "experiments/fractal-transfer",
    })
host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
data = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host]
))
features = {node["id"]: node["features"] for node in data["resolve"]["nodes"]}

def unique(name):
    packages = [p for p in data["packages"] if p["name"] == name]
    if len(packages) != 1:
        raise SystemExit(f"Expected exactly one {name}, found {len(packages)}")
    return packages[0]


for name, path in paths.items():
    package = unique(name)
    manifest = Path(package["manifest_path"]).resolve()
    if package["source"] is not None or manifest != root / path / "Cargo.toml":
        raise SystemExit(f"Unexpected source for {name}: {package['id']}")
    active = features[package["id"]]
    if name == "this-inert-generator" and "composition" not in active:
        raise SystemExit("Native composition is disabled")
    print(name, package["version"], path, *sorted(active))


if args.transfer:
    revision = "07c073fc851797b4f25e66dcfb5f8c4d5fa072d2"
    source = f"git+https://github.com/this-rs/this-3d?rev={revision}#{revision}"
    for name in ("this-3d-lattice", "this-3d-json"):
        package = unique(name)
        if package["source"] != source:
            raise SystemExit(f"Unexpected This-3D source for {name}: {package['id']}")
        print(name, package["version"], source)
