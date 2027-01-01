"""Cross the recorded instruments with the finite model after native selection."""
import hashlib
import itertools
import json
import sys
from pathlib import Path

from finite_verify import ARMS, AXES, key, require, unique_object


def rows(path):
    for line in path.read_bytes().splitlines():
        yield json.loads(line, object_pairs_hook=unique_object)


def record(row):
    return row["case"], row["rotation"], row["reverse"], row["arm"]


def journal(row):
    i, r, rev, arm = record(row)
    order = AXES[r:] + AXES[:r]
    if rev:
        order = order[::-1]
    return f"{arm}-{i}-{int(rev)}-{'-'.join(order)}.json"


def compare(root, connected):
    previous = Path(__file__).resolve().parents[1] / "runs.jsonl"
    original = {(x["case"], x["reverse"], x["arm"]): x for x in rows(previous)}
    model = {key(x): x for x in rows(root / "boundary.jsonl")}
    path = root / "orders" / "runs.jsonl"
    runs = {}
    for row in rows(path):
        k = record(row)
        i, r, rev, arm = k
        require(k not in runs, f"duplicate {k}")
        runs[k] = row
        old = original[i, rev, arm]
        if i % 3 == r:
            require(row == dict(old, rotation=r), f"changed primary result {k}")
        log = (path.parent / journal(row)).read_bytes()
        require(hashlib.sha256(log).hexdigest() == row["journal"], f"wrong journal {k}")
        require(row["spent"] == 12 and row["remaining"] == [0, 0], f"budget {k}")
        results = [row["outcomes"][d] for d in AXES]
        classes = tuple(o["truth"] for o in results)
        mode = "permanent" if classes[0] is None else "available"
        finite = model[mode, r, rev, classes][arm]
        require(row["plan"] == finite["plan"] and [o["live"] for o in results] == finite["live"],
                f"finite projection does not fit instruments {k}")
        for d, o in zip(AXES, results):
            for field in ("truth", "observed", "verification"):
                require(o[field] == old["outcomes"][d][field], f"changed audit {k}/{d}")
            require(o["qualified"] == (o["live"] == [o["truth"]]), f"qualification {k}/{d}")
            require(o["forecast"] in (None, o["observed"]), f"incorrect forecast {k}/{d}")
    expected = itertools.product(range(24), range(3), (False, True), ARMS)
    require(set(runs) == set(expected), "incomplete order matrix")
    if connected:
        live = root / "witness"
        requested = [runs[i, r, False, a] for i, r in [(6, 0), (15, 0), (15, 1)] for a in ARMS]
        require(list(rows(live / "runs.jsonl")) == requested, "different live decisions")
        for row in requested:
            name = journal(row)
            require((live / name).read_bytes() == (path.parent / name).read_bytes(),
                    f"different live proof {name}")
    return runs, hashlib.sha256(path.read_bytes()).hexdigest()


def report(runs, primary):
    orders = [(i, r, rev) for i, r, rev in itertools.product(range(24), range(3), (False, True))
              if (i % 3 == r) == primary]
    result = {"plans_per_arm": len(orders), "purchases_and_audits_per_arm": 12 * len(orders)}
    for criterion in ("class", "novel"):
        yes = {a: set() for a in ARMS}
        for order, a in itertools.product(orders, ARMS):
            for d, o in runs[order + (a,)]["outcomes"].items():
                passed = o["qualified"] if criterion == "class" else o["forecast"] is not None
                if passed:
                    yes[a].add((d, *order))
        counts = {a: {d: sum(k[0] == d for k in yes[a]) for d in AXES} for a in ARMS}
        paired = {a: {"wins": sorted(yes["learned"] - yes[a]),
                      "losses": sorted(yes[a] - yes["learned"])} for a in ARMS[:2]}
        result[criterion] = {"successes": counts, "learned_vs": paired}
    return result


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[2:] not in ([], ["--connected"]):
        sys.exit("usage: python3 orders.py output-dir [--connected]")
    root = Path(sys.argv[1])
    runs, digest = compare(root, sys.argv[2:] == ["--connected"])
    print(json.dumps({"sha256": digest, "primary": report(runs, True),
                      "additional": report(runs, False)}, sort_keys=True, indent=2))
