"""Score immutable predictions after the experiment. No dependency on weights."""
import argparse
from collections import Counter
import json
from hashlib import sha256
from pathlib import Path
import numpy as np
from branch import inputs, rows, emit


def bind(questions, gold, predictions):
    dialogs = inputs(questions)
    expected = rows(gold)
    sources = [rows(p) for p in predictions]
    if any(len(s) != 3 * len(dialogs) for s in sources):
        raise ValueError("unmatched prediction count")
    for pos, (d, g) in enumerate(zip(dialogs, expected, strict=True)):
        if g["id"] != d["id"] or len(g["targets"]) != 3:
            raise ValueError("unmatched dialogue")
        for t, target in enumerate(g["targets"], 3):
            prefix = json.dumps(d["turns"][:t], ensure_ascii=False, separators=(",", ":")).encode()
            refs = sorted(set(target["refs"]))
            if (target["t"] != t or not set(refs) <= set(range(1, t))
                    or (target["status"] == "none") != (not refs)):
                raise ValueError("invalid reference")
            choices = {"recent_1": [t-1], "recent_2": [t-2, t-1]}
            for source in sources:
                r = source[pos * 3 + t - 3]
                if (r["id"], r["t"], r["prefix"]) != (d["id"], t, sha256(prefix).hexdigest()):
                    raise ValueError("wrong prefix")
                for name, result in r["plans"].items():
                    picked = result["inspect"]
                    if (len(set(picked)) != int(name[-1]) or sorted(set(picked)) != picked
                            or not set(picked) <= set(range(1, t))
                            or result["open"] != list(range(t))):
                        raise ValueError("invalid or pruned domain")
                    if choices.setdefault(name, picked) != picked:
                        raise ValueError("runs disagree")
            if any(not set(choices["lexical_1"]) <= set(v) for k, v in choices.items()
                   if k.endswith("_protected_2")):
                raise ValueError("local reserve violated")
            yield dict(id=d["id"], t=t, family=g["family"], status=target["status"],
                       refs=refs, choices=choices, reason=target["reason"])


def hit(r, mode):
    return int(set(r["refs"]) <= set(r["choices"][mode]))


def aggregate(records):
    relevant = [r for r in records if r["refs"]]
    result = {"total": len(records), "eligible": len(relevant),
              "without_source": len(records) - len(relevant), "methods": {}}
    for mode in records[0]["choices"]:
        ref = "lexical_" + mode[-1]
        pairs = Counter((hit(r, ref), hit(r, mode)) for r in relevant)
        result["methods"][mode] = dict(
            complete=pairs[1, 1] + pairs[0, 1], gain=pairs[0, 1], loss=pairs[1, 0],
            any=sum(bool(set(r["refs"]) & set(r["choices"][mode])) for r in relevant),
            sources=sum(len(set(r["refs"]) & set(r["choices"][mode])) for r in relevant),
            required=sum(len(r["refs"]) for r in relevant))
    return result


def compare(records, a, b):
    # Re-sample conversations together, including all of their evaluated turns.
    groups = sorted(set(r["id"] for r in records))
    offsets = []
    changes = []
    for group in groups:
        part = [r for r in records if r["id"] == group and r["refs"]]
        diff = [hit(r, b) - hit(r, a) for r in part]
        changes.extend(diff)
        offsets.append((sum(diff), len(diff)))
    values = np.array(offsets)
    samples = np.random.default_rng(20270102).integers(len(groups), size=(10000, len(groups)))
    differences, counts = values[samples].sum(axis=1).T
    rates = differences[counts > 0] / counts[counts > 0]
    return dict(baseline=a, candidate=b, n=len(changes), gain=changes.count(1),
                loss=changes.count(-1), difference=sum(changes) / len(changes),
                interval=np.quantile(rates, [.025, .975]).tolist())


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("questions", type=Path)
    parser.add_argument("gold", type=Path)
    parser.add_argument("predictions", type=Path, nargs="+")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    records = list(bind(args.questions, args.gold, args.predictions))
    if any(set(r["choices"]) != set(records[0]["choices"]) for r in records):
        raise ValueError("inconsistent conditions")
    # At t=3 two slots see the entire prefix and cannot discriminate methods.
    late = [r for r in records if r["t"] >= 4]
    report = {"all": aggregate(records), "late": aggregate(late)}
    for field in ("family", "t", "status"):
        report[field] = {k: aggregate([r for r in records if r[field] == k])
                         for k in sorted(set(r[field] for r in records))}
    report["paired"] = [
        compare(late, a, b)
        for a, b in [("lexical_2", "graft_protected_2"),
                     ("shuffled_protected_2", "graft_protected_2"),
                     ("identity_protected_2", "graft_protected_2"),
                     ("lexical_2", "direct_protected_2"),
                     ("graft_protected_2", "mean_protected_2"),
                     ("mean_protected_2", "direct_protected_2")]]
    with (args.out / "scores.json").open("x") as f:
        json.dump(report, f, ensure_ascii=False, indent=2)
    with (args.out / "paired.jsonl").open("x") as f:
        for record in records:
            emit(f, record)


if __name__ == "__main__":
    main()
