"""Audit protected plans against the frozen six-purchase #737 benchmark.

The observer replays bits, refusals and interval intersections independently.
Journal hashes identify native checkpoints. This does not recheck SAT proofs.
"""
import hashlib
import itertools
import json
import re
import sys
from pathlib import Path

AXES = ("brain", "3d", "game")
ORDERS = tuple(itertools.product(range(3), (False, True)))
SCENARIOS = ("available", "permanent", "transient")
BUDGETS = ("6", "7", "8")
EXTRA = BUDGETS[1:]
PROBES = {f"{name}/{k}": (i, k) for i, name in enumerate(AXES) for k in range(4)}
# allocation/boundary/finite-summary.json, before the protected policy existed.
REFERENCE = "c50f48c2f1cd1b36fe800bfeaf7593a8087fe48006702a3ed1640e4fafc72f55"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique_object(items):
    obj = dict(items)
    require(len(obj) == len(items), "duplicate JSON key")
    return obj


def universe():
    for rotation, reverse in ORDERS:
        for mode in SCENARIOS:
            brain = (None,) if mode == "permanent" else range(5)
            for classes in itertools.product(brain, range(5), range(5)):
                yield mode, rotation, reverse, classes


def index(raw, arms):
    rows = {}
    expected = set(universe())
    for line, text in enumerate(raw.decode("utf-8").splitlines(), 1):
        row = json.loads(text, object_pairs_hook=unique_object)
        require(type(row) is dict and set(row) == {
            "scenario", "rotation", "reverse", "classes", *arms
        }, f"invalid row {line}")
        mode, rotation, reverse, classes = (row[k] for k in ("scenario", "rotation", "reverse", "classes"))
        require(type(mode) is str and type(rotation) is int and type(reverse) is bool
                and type(classes) is list and all(c is None or type(c) is int for c in classes),
                f"invalid case types at row {line}")
        key = mode, rotation, reverse, tuple(classes)
        require(key in expected and key not in rows, f"invalid or duplicate case {key}")
        rows[key] = row
    require(len(rows) == len(expected), f"missing {len(expected) - len(rows)} cases")
    return rows


def replay(run, case, arm, budget, decisions):
    mode, rotation, reverse, classes = case
    require(type(run) is dict and set(run) == {
        "plan", "answers", "live", "steps", "checks", "journal"
    }, "unexpected plan schema")
    require(type(run["journal"]) is str and re.fullmatch("[0-9a-f]{64}", run["journal"])
            and all(type(run[k]) is int and run[k] >= 0 for k in ("steps", "checks")),
            "invalid counters or journal digest")
    plan, answers = run["plan"], run["answers"]
    require(type(plan) is list and type(answers) is list and len(plan) == len(answers) == budget
            and all(type(p) is str and p in PROBES for p in plan) and len(set(plan)) == budget,
            "short, repeated or unknown probe")
    live = [list(range(5)) for _ in AXES]
    prefix = ()
    first = True
    for probe, answer in zip(plan, answers):
        # The same public prefix must lead to the same decision across all
        # hidden classes AND all three availability regimes.
        node = (rotation, reverse, arm, budget, prefix)
        require(decisions.setdefault(node, probe) == probe, f"anticipation at {node}")
        i, cut = PROBES[probe]
        refused = i == 0 and (mode == "permanent" or (mode == "transient" and first))
        if refused:
            require(answer is None, f"unreported refusal at {probe}")
        else:
            require(type(answer) is int and answer == int(classes[i] > cut), f"bad bit at {probe}")
            live[i] = [c for c in live[i] if int(c > cut) == answer]
        if i == 0:
            first = False
        prefix += ((probe, answer),)
    require(type(run["live"]) is list and run["live"] == live
            and all(type(c) is int for group in run["live"] for c in group),
            "incorrect surviving classes")
    return list(map(set, live))


def report():
    return {"plans": 0, "purchases": 0, "refusals": 0, "steps": 0, "checks": 0,
            "singletons": 0, "strict_subsets": 0, "extra_singletons": 0, "recovered": 0}


def tally(out, run, live, local, learned):
    out["plans"] += 1
    out["purchases"] += len(run["plan"])
    out["refusals"] += run["answers"].count(None)
    for k in ("steps", "checks"):
        out[k] += run[k]
    for name, new, old, target in zip(AXES, live, local, learned):
        require(new <= old, f"lost local information on {name}")
        out["singletons"] += int(len(new) == 1)
        out["strict_subsets"] += int(new < old)
        extra = len(new) == 1 and len(old) > 1
        out["extra_singletons"] += int(extra)
        out["recovered"] += int(extra and len(target) == 1)


def matched_report():
    return {**report(), "vs": {
        arm: {"reference_singletons": 0, "wins": 0, "losses": 0,
              "wins_by_axis": dict.fromkeys(AXES, 0), "losses_by_axis": dict.fromkeys(AXES, 0)}
        for arm in ("local6", "learned6", "local_plus")
    }}


def tally_matched(out, run, live, local, learned, same_budget):
    # Keep the six-purchase inclusion check as well as the new matched one.
    tally(out, run, live, local, learned)
    for arm, reference in (("local6", local), ("learned6", learned), ("local_plus", same_budget)):
        stats = out["vs"][arm]
        for name, new, old in zip(AXES, live, reference):
            if arm == "local_plus":
                require(new <= old, f"lost same-budget local information on {name}")
            stats["reference_singletons"] += int(len(old) == 1)
            if (len(new) == 1) != (len(old) == 1):
                result = "wins" if len(new) == 1 else "losses"
                stats[result] += 1
                stats[result + "_by_axis"][name] += 1


def verify(reference, protected):
    require(hashlib.sha256(reference).hexdigest() == REFERENCE, "reference drift from #737")
    baseline = index(reference, ("local", "allocation", "learned"))
    current = index(protected, ("protected", "matched", "local_plus"))
    totals = {b: report() for b in BUDGETS}
    scenarios = {s: {b: report() for b in BUDGETS} for s in SCENARIOS}
    matched = {b: matched_report() for b in EXTRA}
    matched_scenarios = {s: {b: matched_report() for b in EXTRA} for s in SCENARIOS}
    decisions = {}
    for case in universe():
        try:
            local, learned = (replay(baseline[case][a], case, a, 6, decisions)
                              for a in ("local", "learned"))
            row = current[case]
            for arm, budgets in (("protected", BUDGETS), ("matched", EXTRA), ("local_plus", EXTRA)):
                require(type(row[arm]) is dict and set(row[arm]) == set(budgets),
                        f"missing or extra budget for {arm}")
            for b in BUDGETS:
                run = row["protected"][b]
                live = replay(run, case, "protected", int(b), decisions)
                for out in (totals[b], scenarios[case[0]][b]):
                    tally(out, run, live, local, learned)
            for b in EXTRA:
                run = row["matched"][b]
                live = replay(run, case, "matched", int(b), decisions)
                same_budget = replay(row["local_plus"][b], case, "local_plus", int(b), decisions)
                for out in (matched[b], matched_scenarios[case[0]][b]):
                    tally_matched(out, run, live, local, learned, same_budget)
        except ValueError as exc:
            raise ValueError(f"{case}: {exc}") from exc
    gains = [totals[b]["recovered"] for b in BUDGETS]
    require(gains == [0, 522, 770], f"unexpected recovered gains {gains}")
    return {"reference_sha256": REFERENCE, "sha256": hashlib.sha256(protected).hexdigest(),
            "rows": len(current), "totals": totals, "scenarios": scenarios,
            "matched": {"totals": matched, "scenarios": matched_scenarios}}


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: python3 finite_verify.py output-dir")
    root = Path(sys.argv[1])
    try:
        result = verify((root / "boundary.jsonl").read_bytes(), (root / "protected.jsonl").read_bytes())
        print(json.dumps(result, sort_keys=True, indent=2))
    except (OSError, ValueError) as error:
        sys.exit(str(error))
