"""Audit the follow-up separately. Read all original journals before comparing.

The two same-budget local controls are binding. The first scoped experiment
is a third, descriptive comparison on the same cases, not a new holdout.
"""
import argparse
import json
from pathlib import Path
import sys

import verify as v


CONTROLS = ("local", "informed")


def protected(delta):
    return not (delta["lost_information"] or delta["class"]["losses"]
                or delta["novel"]["losses"])


def audit(root, reference, live=False):
    original, controls = v.verify(reference, live)
    directory = root / "dual"
    bank = v.panel(directory)
    v.match(bank[3], original["sha256"]["monitor"], "changed panel")
    raw = (directory / "preparation.json").read_bytes()
    reports = v.preparation(raw, ("dual-reserve/1",), 300)
    runs, run_hash = v.trials(directory, bank, reports, ("dual",), {"dual": 0}, ("dual",))
    baselines = CONTROLS + ("scoped",)
    result = v.summarize({**controls, **runs}, baselines + ("dual",), baselines)
    deltas = result["paired"]["dual"]
    checks = {name: protected(deltas[name]) for name in CONTROLS}
    result.update(paired={"dual": deltas}, protected=checks, preparation=reports,
                  recovery=v.recovery(directory, runs, bank[2], "dual"),
                  reference=original["sha256"],
                  sha256=dict(monitor=bank[3], preparation=v.digest(raw), runs=run_hash))
    if live:
        result["live"] = v.live_replay(directory, runs, reports, ("dual",))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--reference", type=Path, help="directory containing fresh/ if separate")
    parser.add_argument("--live", action="store_true")
    args = parser.parse_args()
    try:
        report = audit(args.root, args.reference or args.root, args.live)
        print(json.dumps(report, sort_keys=True, indent=2))
        if not all(report["protected"].values()):
            sys.exit("dual lost information or a validated outcome")
    except (OSError, KeyError, TypeError, IndexError, ValueError) as error:
        sys.exit(f"invalid campaign: {error}")
