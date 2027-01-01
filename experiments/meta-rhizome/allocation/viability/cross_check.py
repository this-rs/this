"""Cross-check reserve bounds against independent counts and recorded prefixes."""
import json
import sys
from pathlib import Path
from interval_bounds import maxima
from finite_verify import AXES, require, unique_object


def load(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_object)


def rows(path):
    for line in path.read_bytes().splitlines():
        yield json.loads(line, object_pairs_hook=unique_object)


def check(root):
    reports = load(root / "reserved/preparation.json")
    reach = {}
    references = [[] for _ in range(6)]
    counts = {}
    baseline = list(rows(root / "boundary.jsonl"))
    for ref, row in zip(baseline, rows(root / "protected.jsonl")):
        fields = ("rotation", "reverse", "scenario", "classes")
        require(all(row[k] == ref[k] for k in fields), "unpaired panel")
        order = 2 * row["rotation"] + int(row["reverse"])
        references[order].append((ref, row))
        for arm, prefix, slot in (("protected", "safe", 0), ("matched", "matched", 1),
                                  ("local_plus", "local", None)):
            for b, trial in row[arm].items():
                key = (order, prefix + b, row["scenario"], tuple(row["classes"]))
                require(key not in reach, "duplicate outcome")
                reach[key] = trial
                if slot is None:
                    continue
                i = order * 3 + (0 if not slot else int(b) - 6)
                score = counts.setdefault((i, int(b)), {"isolated": 0, "recovered": 0})
                for live, local, other in zip(trial["live"], ref["local"]["live"], ref["learned"]["live"]):
                    if len(live) == 1:
                        score["isolated"] += 1
                        score["recovered"] += len(local) > 1 and len(other) == 1
    require(len(reach) == 1650 * 7 and len(counts) == 30, "partial panel")
    for (i, budget), value in counts.items():
        require(value == reports[i]["best"][budget], f"unattained bound {i}/{budget}")

    for order, panel in enumerate(references):
        for slot, matched in enumerate((None, 7, 8)):
            for b, upper in maxima(panel, matched).items():
                actual = counts[order * 3 + slot, b]
                require(upper == (actual["recovered"], actual["isolated"]),
                        f"interval bound differs at {order}/{slot}/{b}")

    for row in rows(root / "reserved/runs.jsonl"):
        # This lookup uses controls only once the campaign is closed.
        order = 2 * row["rotation"] + int(row["reverse"])
        observed = [row["outcomes"][d] for d in AXES]
        truth = tuple(r["truth"] for r in observed)
        mode = "permanent" if truth[0] is None else "available"
        trial = reach[order, row["arm"], mode, truth]
        require(trial["plan"] == row["plan"] and trial["live"] == [r["live"] for r in observed],
                f"plan outside model {order}/{row['arm']}/{row['case']}")
    journal = load(root / "reserved/safe6-15-0-3d-game-brain.json")
    fourth = journal["events"][3]["Acquire"]
    pool = fourth["alternatives"]["pool"]
    choices = {c["probe"]: c["allocation"]["reserve"] for c in pool}
    require(choices[7]["margin"] == -1 and choices[7]["need"] == 4
            and {k for k, v in choices.items() if v["admissible"]} == {6, 8}
            and fourth["probe"] in (6, 8), "missing case 15 counterexample")
    print("All 30 bounds attained. Producer and finite plans agree. Case 15 verified.")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
