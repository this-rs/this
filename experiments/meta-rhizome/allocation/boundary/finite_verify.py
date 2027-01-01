"""Audit the finite ordinal campaign without reading native solver state."""
import hashlib
import itertools
import json
import re
import sys
from pathlib import Path

AXES = ("brain", "3d", "game")
ARMS = ("local", "allocation", "learned")
SCENARIOS = ("available", "permanent", "transient")
PROBES = {f"{name}/{k}": (i, k) for i, name in enumerate(AXES) for k in range(4)}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique_object(items):
    obj = dict(items)
    require(len(obj) == len(items), "duplicate JSON key")
    return obj


def universe():
    for scenario, rotation, reverse in itertools.product(SCENARIOS, range(3), (False, True)):
        brain = (None,) if scenario == "permanent" else range(5)
        for classes in itertools.product(brain, range(5), range(5)):
            yield scenario, rotation, reverse, classes


def key(row):
    require(type(row) is dict and set(row) == {
        "scenario", "rotation", "reverse", "classes", *ARMS
    }, "unexpected row structure")
    classes = row["classes"]
    require(type(row["scenario"]) is str and type(row["rotation"]) is int
            and type(row["reverse"]) is bool and type(classes) is list
            and all(c is None or type(c) is int for c in classes), "invalid case types")
    return row["scenario"], row["rotation"], row["reverse"], tuple(classes)


def check_run(run, arm, case, decisions):
    scenario, rotation, reverse, classes = case
    require(type(run) is dict and set(run) == {
        "plan", "answers", "live", "journal", "steps", "checks"
    }, "unexpected run structure")
    require(type(run["journal"]) is str and re.fullmatch("[0-9a-fA-F]{64}", run["journal"])
            and all(type(run[k]) is int and run[k] >= 0 for k in ("steps", "checks")),
            "invalid digest or counters")
    plan, answers = run["plan"], run["answers"]
    require(type(plan) is list and type(answers) is list and len(plan) == len(answers) == 6
            and all(type(p) is str and p in PROBES for p in plan)
            and len(set(plan)) == 6, "invalid or repeated probes")

    live = [list(range(5)) for _ in AXES]
    prefix = ()
    first_brain = True
    for p, answer in zip(plan, answers):
        # The decision key excludes the scenario, hidden classes and current answer.
        node = (arm, rotation, reverse, prefix)
        require(decisions.setdefault(node, p) == p, f"anticipation at {node}")
        i, cut = PROBES[p]
        refused = i == 0 and (scenario == "permanent" or (scenario == "transient" and first_brain))
        if refused:
            require(answer is None, f"expected refusal at {p}")
        else:
            require(type(answer) is int and answer == int(classes[i] > cut), f"wrong answer at {p}")
            live[i] = [c for c in live[i] if int(c > cut) == answer]
        if i == 0:
            first_brain = False
        prefix += ((p, answer),)
    # List equality alone would accept booleans and floating-point class indices.
    require(type(run["live"]) is list and run["live"] == live
            and all(type(c) is int for group in run["live"] for c in group), "wrong live sets")


def counts():
    return dict.fromkeys(AXES, 0)


def summary():
    return {
        "plans": 0,
        "singletons": {arm: counts() for arm in ARMS},
        "learned_vs": {arm: {"wins": counts(), "losses": counts(),
                             "plans_with_losses": 0, "first_loss": {}} for arm in ARMS[:2]},
    }


def tally(out, row):
    out["plans"] += 1
    solved = {a: {i for i, live in enumerate(row[a]["live"]) if len(live) == 1} for a in ARMS}
    for arm, indices in solved.items():
        for i in indices:
            out["singletons"][arm][AXES[i]] += 1
    for arm, pair in out["learned_vs"].items():
        for i in solved["learned"] - solved[arm]:
            pair["wins"][AXES[i]] += 1
        losses = solved[arm] - solved["learned"]
        pair["plans_with_losses"] += int(bool(losses))
        for i in losses:
            engine = AXES[i]
            pair["losses"][engine] += 1
            if engine not in pair["first_loss"]:
                pair["first_loss"][engine] = {
                    **{k: row[k] for k in ("rotation", "reverse", "classes")},
                    arm: row[arm]["plan"], "learned": row["learned"]["plan"],
                    "remaining": row["learned"]["live"][i],
                }


def verify(raw):
    rows, decisions = {}, {}
    expected = set(universe())
    for line, text in enumerate(raw.decode("utf-8").splitlines(), 1):
        try:
            row = json.loads(text, object_pairs_hook=unique_object)
            case = key(row)
            require(case in expected and case not in rows, f"unexpected or duplicate case {case}")
            for arm in ARMS:
                check_run(row[arm], arm, case, decisions)
            if case[0] == "available":
                require(row["local"]["plan"] == row["allocation"]["plan"] == row["learned"]["plan"],
                        "different plans without refusals")
            rows[case] = row
        except ValueError as exc:
            raise ValueError(f"line {line}: {exc}") from exc
    require(len(rows) == len(expected), f"missing {len(expected) - len(rows)} cases")
    results = {s: summary() for s in SCENARIOS}
    for case in universe():  # Stable witness order independent of the input order.
        tally(results[case[0]], rows[case])
    return {"sha256": hashlib.sha256(raw).hexdigest(), "rows": len(rows), "scenarios": results}


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: python3 finite_verify.py traces.jsonl")
    try:
        print(json.dumps(verify(Path(sys.argv[1]).read_bytes()), sort_keys=True, indent=2))
    except (OSError, ValueError) as error:
        sys.exit(str(error))
