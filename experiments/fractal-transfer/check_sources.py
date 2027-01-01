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
    paths.update({"this-brain": "crates/this-brain",
                  "this-fractal-transfer": "experiments/fractal-transfer"})
host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
data = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host]
))
features = {node["id"]: node["features"] for node in data["resolve"]["nodes"]}
for name, path in paths.items():
    packages = [p for p in data["packages"] if p["name"] == name]
    if len(packages) != 1:
        raise SystemExit(f"Expected exactly one {name}, found {len(packages)}")
    package = packages[0]
    if package["source"] is not None or Path(package["manifest_path"]).resolve() != root / path / "Cargo.toml":
        raise SystemExit(f"Unexpected source for {name}: {package['id']}")
    active = features[package["id"]]
    if name == "this-inert-generator" and "composition" not in active:
        raise SystemExit("Native composition is disabled")
    print(name, package["version"], path, *sorted(active))
