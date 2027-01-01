"""Replay the six-purchase arms without reading earlier campaigns.

The public history of the scoped arm gains one bit only upon a paid
permanent refusal. Counters and journal digests are recorded by Rust.
Replay checks the interval logic and budgets, not the underlying SAT work.
"""
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from viability.finite_verify import AXES, SCENARIOS, index, replay, require, universe

ARMS = ("local", "compact", "scoped")
DUAL_ARMS = ("local", "informed", "dual", "blind")
BUDGET = 6


def verify_signal(ordinary, scoped, permanent):
    if not permanent or None not in ordinary["answers"]:
        require(ordinary == scoped, "changed run without a factor refusal")
    else:
        paid = ordinary["answers"].index(None) + 1
        for field in ("plan", "answers"):
            require(scoped[field][:paid] == ordinary[field][:paid], "anticipated factor refusal")
        require(scoped["answers"].count(None) == 1, "retried a certified unavailable factor")
        require(scoped["journal"] != ordinary["journal"], "unrecorded factor refusal")


def verify_case(row, case, decisions, dual=False):
    permanent = case[0] == "permanent"
    sources = {"informed": "local", "dual": "blind"} if dual else {"scoped": "compact"}
    live = {}
    for arm in DUAL_ARMS if dual else ARMS:
        run = row[arm]
        # A scoped policy may distinguish the two kinds of refusal only
        # after payment. The public prefix through payment is checked below.
        policy = arm + "-certified" if arm in sources and permanent else arm
        live[arm] = replay(run, case, policy, BUDGET, decisions)
        require(0 < run["steps"] <= 2 * BUDGET * 1_000_000, f"{arm} steps out of bounds")
    for scoped, ordinary in sources.items():
        verify_signal(row[ordinary], row[scoped], permanent)
    comparisons = (("dual", "local"), ("dual", "informed"), ("blind", "local")) if dual else (
        ("compact", "local"), ("scoped", "local"))
    for arm, baseline in comparisons:
        for axis, new, old in zip(AXES, live[arm], live[baseline]):
            require(new <= old, f"{arm} lost {baseline} information on {axis}")
    return live


def summary(arms=ARMS):
    result = {
        arm: {"plans": 0, "purchases": 0, "refusals": 0, "steps": 0, "checks": 0,
              "singletons": dict.fromkeys(AXES, 0), "strict_subsets": dict.fromkeys(AXES, 0),
              "extra_singletons": dict.fromkeys(AXES, 0)}
        for arm in arms
    }
    if "dual" in result:
        result["dual"]["strict_subsets_vs_informed"] = dict.fromkeys(AXES, 0)
        result["dual"]["extra_singletons_vs_informed"] = dict.fromkeys(AXES, 0)
        result["informed"]["lost_singletons_vs_local"] = dict.fromkeys(AXES, 0)
    return result


def tally(out, row, live):
    for arm, totals in out.items():
        run = row[arm]
        totals["plans"] += 1
        totals["purchases"] += len(run["plan"])
        totals["refusals"] += run["answers"].count(None)
        for field in ("steps", "checks"):
            totals[field] += run[field]
        for axis, new, local in zip(AXES, live[arm], live["local"]):
            totals["singletons"][axis] += int(len(new) == 1)
            totals["strict_subsets"][axis] += int(new < local)
            totals["extra_singletons"][axis] += int(len(new) == 1 < len(local))
    if "dual" in out:
        for axis, new, informed, local in zip(AXES, live["dual"], live["informed"], live["local"]):
            out["dual"]["strict_subsets_vs_informed"][axis] += int(new < informed)
            out["dual"]["extra_singletons_vs_informed"][axis] += int(len(new) == 1 < len(informed))
            out["informed"]["lost_singletons_vs_local"][axis] += int(len(local) == 1 < len(informed))


def verify(raw, dual=False):
    arms = DUAL_ARMS if dual else ARMS
    rows = index(raw, arms)
    decisions = {}
    totals = summary(arms)
    scenarios = {s: summary(arms) for s in SCENARIOS}
    for case in universe():
        row = rows[case]
        try:
            live = verify_case(row, case, decisions, dual)
        except ValueError as exc:
            raise ValueError(f"{case}: {exc}") from exc
        tally(totals, row, live)
        tally(scenarios[case[0]], row, live)
    result = {"sha256": hashlib.sha256(raw).hexdigest(), "rows": len(rows),
              "totals": totals, "scenarios": scenarios}
    if dual:
        # The blind repetition only adds worlds in the permanent regime.
        result["guard_worlds_across_orders"] = totals["dual"]["plans"] + scenarios["permanent"]["blind"]["plans"]
    return result


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[2:] not in ([], ["--dual"]):
        sys.exit("usage: python3 -B finite.py OUTPUT_DIRECTORY [--dual]")
    try:
        dual = sys.argv[2:] == ["--dual"]
        path = Path(sys.argv[1])
        if path.is_dir():
            path = path / ("dual.jsonl" if dual else "conditional.jsonl")
        print(json.dumps(verify(path.read_bytes(), dual), sort_keys=True, indent=2))
    except (OSError, ValueError) as error:
        sys.exit(str(error))
