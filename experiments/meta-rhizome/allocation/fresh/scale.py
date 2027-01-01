"""Audit the fixed sequence of combinations, including one cold preparation."""
from collections import Counter
import json
from pathlib import Path
import sys

import verify as v
from dual import protected


def audit(root):
    directory = root / "dual-scale"
    bank = v.panel(directory)
    raw = (directory / "preparation.json").read_bytes()
    reports = v.preparation(raw, ("dual-reserve/1",), 300)
    v.require(raw == (root / "dual" / "preparation.json").read_bytes(), "changed guard")
    arms = ("local", "informed", "dual")
    shifts = range(1, 12)
    orders = [(i + 24*k, r, rev) for k in shifts for i, r, rev in v.ORDERS]
    runs, run_hash = v.trials(directory, bank, reports, arms, {"dual": 0},
                              ("informed", "dual"), orders)
    setup = sum((Counter(r["preparation"]) for r in reports), Counter())
    work = {a: Counter(steps=0, checks=0) for a in arms}
    for key in ("steps", "checks"):
        work["dual"][key] = setup[key]
    cumulative = []
    for k in shifts:
        batch = {(i, r, rev, a): runs[i + 24*k, r, rev, a]
                 for i, r, rev in v.ORDERS for a in arms}
        result = v.summarize(batch, arms, arms[:2])
        for a in arms[:2]:
            v.require(protected(result["paired"]["dual"][a]), f"shift {k} lost {a}")
        for a in arms:
            score = result["arms"][a]
            for key in ("steps", "checks", "spent", "search_refusals", "audit_refusals"):
                work[a][key] += score["costs"][key]
            for metric, stat in score["scores"].items():
                v.require(stat["wrong"] == 0, f"shift {k} contradicted {a}")
                work[a][metric] += stat["correct"]
                for axis, n in stat["by_axis"].items():
                    work[a][f"{metric}_{axis}"] += n
        cumulative.append(dict(shift=k, plans_per_arm=k*len(v.ORDERS),
                               arms={a: dict(w) for a, w in work.items()}))
    return dict(preparation=setup, cumulative=cumulative, runs=run_hash, monitor=bank[3])


if __name__ == "__main__":
    print(json.dumps(audit(Path(sys.argv[1])), sort_keys=True, indent=2))
