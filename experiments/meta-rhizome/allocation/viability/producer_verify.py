"""Recompute the producer panel without importing the selector or its scorer.

One matched observation is (engine, case, rotation, reverse). Orders reuse
the same physical inputs. The paired counts are descriptive, not IID trials.
This checks the claimed work counters and observations, not the SAT proofs.
"""
import argparse
import hashlib
import itertools
import json
import re
from bisect import bisect_right
from pathlib import Path

ALLOCATION = Path(__file__).resolve().parents[1]
AXES = ("brain", "3d", "game")
ORDERS = tuple(itertools.product(range(24), range(3), (False, True)))
WITNESSES = ((6, 0, False), (6, 1, False), (15, 1, False), (21, 1, False))
BASE = {"local": 6, "allocation": 6, "learned": 6}
SAFE = {"safe6": 6, "safe7": 7, "safe8": 8}
MATCHED = {"matched7": 7, "matched8": 8}
GUARDED = {**SAFE, **MATCHED}
RESERVED = {**GUARDED, "local7": 7, "local8": 8}
VERSION = "refinement-reserve/1"
SLICE = 1_000_000
BANK = "771a6c89001a82031fbb17213220918c31ef44e7f308d686cff3fc178d416bc0"
REFERENCE = "c621389b1a16493da6374f09fa72c587159d7f49478969fe3c338837dce82514"


def require(condition, context):
    if not condition:
        raise ValueError(context)


def unique(pairs):
    result = dict(pairs)
    require(len(pairs) == len(result), "duplicate JSON key")
    return result


def decode(raw):
    return json.loads(raw, object_pairs_hook=unique)


def compact(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False,
                      allow_nan=False).encode()


def match(actual, expected, context):
    # JSON booleans, integers and floats must remain distinguishable.
    require(compact(actual) == compact(expected), context)


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def bank(root):
    """Pin #737 and bind the frozen frames to the native receipt identities."""
    monitor = decode((root / "monitor.json").read_bytes())
    require(digest(compact(monitor)) == BANK, "changed Monitor view")
    receipts = {r["origin"]["stamp"]["object"]["id"]: r for r in monitor["receipts"]}
    require(len(receipts) == len(monitor["receipts"]) == 432, "receipt matrix")
    for manifest, signature in (
        ("INPUTS", "40f819099a2958661f097fead37fe07c101c49e2087f0842c6196552e456933e"),
        ("ACQUISITIONS", "14e4134e51a964d1072c3a804d7c7f92bd6146c70c7cae754f82398339dc92bc"),
    ):
        raw = (ALLOCATION / manifest).read_bytes()
        require(digest(raw) == signature, manifest)
        for line in raw.decode().splitlines():
            sha, filename = line.split()
            require(digest((ALLOCATION / filename).read_bytes()) == sha, filename)
    cases, samples = {}, {}
    for d in AXES:
        cases[d] = decode((ALLOCATION / "cases" / f"{d}.json").read_bytes())
        lines = (ALLOCATION / "packets" / f"{d}.jsonl").read_bytes().splitlines()
        require(len(lines) == 144 and len(cases[d]) == 24, d)
        for i, line in enumerate(lines):
            case, probe = divmod(i, 6)
            packet = decode(line)
            frame = packet["frame"]
            address = f"{d}/holdout-{case}-{probe}"
            receipt = receipts[address]
            require(frame["object"] == frame["stream"] == address and receipt["cost"] == 1,
                    address)
            value = frame["readings"].get("value")
            if value is None:
                require("Err" in receipt["reading"], address)
            else:
                # The frozen panel has no conflicts. A changed oracle cannot be scored.
                match([receipt["reading"]["Ok"]["value"], packet["oracle"]],
                      [value, value], address)
            samples[d, case, probe] = value, receipt["proof"]
    return cases, samples


def layout(key):
    case, rotation, reverse, arm = key
    domains = AXES[rotation:] + AXES[:rotation]
    if reverse:
        domains = domains[::-1]
    return domains, f"{arm}-{case}-{int(reverse)}-{'-'.join(domains)}"


def experiment(domains, case, d, p):
    codes = range(5) if p == 4 else (int(k > p) for k in range(5))
    return dict(factor=domains.index(d), context=f"{d}/holdout-{case}-{p}",
                cost=1, predictions=list(map(str, codes)))


def preparation(raw):
    reports = decode(raw)
    require(type(reports) is list and len(reports) == 18, "preparation orders")
    pins = set()
    for i, report in enumerate(reports):
        match([report[k] for k in ("version", "fallible", "worlds", "reference", "matched")],
              [VERSION, "brain", 275, 6, (None, 7, 8)[i % 3]], f"preparation {i}")
        pin = report["pin"]
        require(re.fullmatch("[0-9a-f]{64}", pin) and pin not in pins, f"pin {i}")
        pins.add(pin)
    return reports


def guarded_choice(choice, certificate, unused, remaining, root_score, where):
    """Pool positions are solver variables. They differ from study probe IDs."""
    alternatives = choice["alternatives"]
    pool = alternatives["pool"]
    match([c["probe"] for c in pool], sorted(unused), f"alternatives {where}")
    selected = certificate["plan"]["selected"][2]
    require(type(selected) is int and 0 <= selected < len(pool)
            and pool[selected]["probe"] == choice["probe"], f"selected probe {where}")
    optimum = pool[selected]["allocation"]["reserve"]["optimum"]
    require(isinstance(optimum, dict), f"optimum {where}")
    if len(unused) == 12:
        match(optimum, root_score, f"initial optimum {where}")
    banned = []
    for k, candidate in enumerate(pool):
        proof = candidate["allocation"]["reserve"]
        context = f"{where} alternative {k}"
        need = proof["need"]
        require(need is None or (type(need) is int and need > 0), context)
        margin = None if need is None else remaining - need
        allowed = compact(proof["score"]) == compact(optimum)
        match([proof["version"], proof["remaining"], proof["margin"],
               proof["optimum"], proof["admissible"]],
              [VERSION, remaining, margin, optimum, allowed], context)
        if allowed:
            require(margin is not None and margin >= 0, context)
        else:
            require(k != selected, f"inadmissible selection {context}")
            banned.append([[2, k]])
    # Method incompatibilities contain multiple literals. The hard bans
    # must each be a unary clause on the acquisition slot, with no extras.
    unary = [clause for clause in alternatives["forbidden"] if len(clause) == 1]
    match(sorted(unary), banned, f"forbidden {where}")


def replay(directory, key, row, budget, panel, prefixes, reports):
    cases, samples = panel
    case, rotation, reverse, arm = key
    domains, slug = layout(key)
    raw = (directory / f"{slug}.json").read_bytes()
    require(digest(raw) == row["journal"], f"checkpoint {slug}")
    log = decode(raw)
    if arm.startswith("local"):
        require(log["schema"] == 1 and "transfer" not in log, f"foreign credit {slug}")
    else:
        require(log["schema"] == 2 and log["transfer"]["sources"], f"missing credit {slug}")
        match(log["transfer"]["steps"], list(range(budget)), f"credit steps {slug}")
    if arm in GUARDED:
        # Within each order the three reports cover safe6–8, matched7, matched8.
        slot = 0 if arm in SAFE else budget - 6
        report = reports[3 * (2 * rotation + int(reverse)) + slot]
        match([log["transfer"]["reserve"], log["transfer"]["sources"]],
              [VERSION, [report["pin"]]], f"reserve source {slug}")
    probes = [(d, p) for p in (reversed(range(4)) if reverse else range(4)) for d in domains]
    factors = [dict(id=d, scope="Parameter", models=[f"crossings-{k}" for k in range(5)])
               for d in domains]
    pool = [experiment(domains, case, d, p) for d, p in probes]
    match(log["study"], dict(objective=f"allocation/1/{slug}/{BANK}", revision=1,
                             policy="Adaptive", factors=factors, pool=pool, grafts=[],
                             units=budget, steps=2 * SLICE * budget, slice=SLICE,
                             **{"lambda": 1}), f"study {slug}")
    require(len(row["plan"]) == budget and len(set(row["plan"])) == budget,
            f"budget or repeated purchase {slug}")
    events = log["events"]
    reads = {d: [] for d in domains}
    outcomes = {d: dict(live=list(range(5)), steps=0, checks=0, search=0,
                        conflicts=0, refusals=0) for d in domains}
    history = ()
    unused = set(range(len(probes)))
    for n, label in enumerate(row["plan"]):
        where = f"{slug} purchase {n}"
        entry = events[n]
        require(len(entry) == 1, where)
        tag, e = next(iter(entry.items()))
        choice = e["selection"] if tag == "Refused" else e
        index = choice["probe"]
        require(type(index) is int and 0 <= index < len(probes), where)
        match(e["cost"], 1, where)
        d, p = probes[index]
        require(label == f"{d}/{p}", where)
        # Repeated observable prefixes in this panel must induce the same decision.
        require(prefixes.setdefault((arm, rotation, reverse, history), label) == label, where)
        value, source = samples[d, case, p]
        history += ((label, value),)
        out = outcomes[d]
        out["search"] += 1
        if value is None:
            require(tag == "Refused" and e["source"] == source, where)
            out["refusals"] += 1
            work = [e["selection"]["certificate"]]
        else:
            before = out["live"]
            after = [k for k in before if int(k > p) == value]
            require(after and tag == "Acquire", where)
            match(e["sample"], dict(source=source, value=str(value)), where)
            match([e["before"], e["after"], e["refuted"], e["depends"]],
                  [before, after, sorted(set(before) - set(after)), reads[d]], where)
            reads[d].append(n)
            out["live"] = after
            work = [e["selection"], e["projection"]]
        if arm in GUARDED:
            guarded_choice(choice, work[0], unused, budget - n, report["best"][budget], where)
        unused.remove(index)
        for certificate in work:
            for field in ("steps", "checks"):
                count = certificate[field]
                require(type(count) is int and count >= 0, where)
                out[field] += count
            require(certificate["steps"] <= SLICE, where)

    reviews = []
    for d, out in outcomes.items():
        cuts, novel = (cases[d][case][k] for k in ("cuts", "novel"))
        live = out["live"]
        magnitude, numeric_proof = samples[d, case, 4]
        observed, novel_proof = samples[d, case, 5]
        truth = None if magnitude is None else bisect_right(cuts, magnitude)
        singleton = live[0] if len(live) == 1 else None
        forecast = None
        if live[0] > 0 and cuts[live[0] - 1] >= novel:
            forecast = 1
        elif live[-1] < 4 and cuts[live[-1]] <= novel:
            forecast = 0
        if singleton is not None and truth is not None:
            require(truth == singleton, f"contradictory review {slug}/{d}")
            reviews.append({"Review": dict(test=experiment(domains, case, d, 4),
                                           sample=dict(source=numeric_proof, value=str(truth)),
                                           depends=reads[d], accepted=True, affected=[])})
        out["class"] = singleton
        out["refusals"] += (truth is None) + (observed is None)
        out.update(truth=truth, qualified=truth is not None and singleton == truth,
                   forecast=forecast, observed=observed, verification=[numeric_proof, novel_proof])
    match(events[budget:], reviews, f"review {slug}")
    match(row["outcomes"], outcomes, f"outcomes {slug}")
    for field in ("steps", "checks"):
        match(row[field], sum(out[field] for out in outcomes.values()), f"{slug} {field}")
    match([row["spent"], row["remaining"]], [budget + 6, [0, 0]], f"accounting {slug}")


def matrix(directory, orders, arms, panel, reports=None, reference=None):
    raw = (directory / "runs.jsonl").read_bytes()
    if arms == BASE:
        require(digest(raw) == REFERENCE, "changed #737 orders")
    expected = {(*order, a) for order in orders for a in arms}
    runs, prefixes = {}, {}
    for line in raw.splitlines():
        row = decode(line)
        key = tuple(row[k] for k in ("case", "rotation", "reverse", "arm"))
        require(tuple(map(type, key)) == (int, int, bool, str)
                and key in expected and key not in runs, f"unexpected or duplicate {key}")
        if reference is None:
            replay(directory, key, row, arms[key[3]], panel, prefixes, reports)
        else:
            match(row, reference[key], f"live result {key}")
            filename = layout(key)[1] + ".json"
            require((directory / filename).read_bytes()
                    == (directory.parent / "reserved" / filename).read_bytes(), filename)
        runs[key] = row
    require(runs.keys() == expected, f"incomplete {directory.name} matrix")
    return runs, digest(raw)


def summarize(runs):
    totals, passed = {}, {}
    for arm, budget in {**BASE, **RESERVED}.items():
        rows = [runs[(*order, arm)] for order in ORDERS]
        label = f"{arm}6" if arm in BASE else arm
        axes = {}
        for d in AXES:
            tests = {o: runs[(*o, arm)]["outcomes"][d] for o in ORDERS}
            audit = sum((x["truth"] is None) + (x["observed"] is None) for x in tests.values())
            stats = {k: sum(x[k] for x in tests.values())
                     for k in ("search", "refusals", "steps", "checks", "conflicts")}
            stats.update(search_refusals=stats["refusals"] - audit, audit_refusals=audit)
            for metric, answer, target in (("class", "class", "truth"),
                                           ("novel", "forecast", "observed")):
                correct = {o for o, x in tests.items() if x[target] is not None
                           and x[answer] == x[target]}
                passed[label, d, metric] = correct
                missing = sum(x[target] is None for x in tests.values())
                abstained = sum(x[target] is not None and x[answer] is None for x in tests.values())
                stats[metric] = dict(correct=len(correct), unavailable=missing, abstained=abstained,
                                     wrong=len(tests) - len(correct) - missing - abstained)
            axes[d] = stats
        costs = {k: sum(stats[k] for stats in axes.values())
                 for k in ("search", "refusals", "search_refusals", "audit_refusals",
                           "steps", "checks", "conflicts")}
        costs.update(spent=sum(r["spent"] for r in rows), audits=6 * len(rows),
                     reserved_steps=2 * SLICE * budget * len(rows))
        scores = {m: {k: sum(stats[m][k] for stats in axes.values())
                      for k in ("correct", "unavailable", "abstained", "wrong")}
                  for m in ("class", "novel")}
        totals[label] = dict(axes=axes, costs=costs, scores=scores)

    paired = {}
    for arm, budget in GUARDED.items():
        protected = {"local6": "local"}
        if arm in MATCHED:
            protected[f"local{budget}"] = f"local{budget}"
        paired[arm] = {}
        for label, local_arm in protected.items():
            strict = dict.fromkeys(AXES, 0)
            for order, d in itertools.product(ORDERS, AXES):
                guarded = set(runs[(*order, arm)]["outcomes"][d]["live"])
                local = set(runs[(*order, local_arm)]["outcomes"][d]["live"])
                require(guarded <= local, f"survivor loss {arm} vs {label} {order} {d}")
                strict[d] += guarded < local
            paired[arm][f"strict_subsets_vs_{label}"] = strict
        for baseline in sorted({"local6", "learned6", f"local{budget}"}):
            comparisons = {}
            for metric in ("class", "novel"):
                wins, losses, axes = [], [], {}
                for d in AXES:
                    a, b = passed[arm, d, metric], passed[baseline, d, metric]
                    wins.extend((d, *o) for o in sorted(a - b))
                    losses.extend((d, *o) for o in sorted(b - a))
                    axes[d] = dict(gains=len(a - b), regressions=len(b - a))
                require(baseline not in protected or not losses,
                        f"{arm} vs {baseline} {metric} lost {losses}")
                comparisons[metric] = dict(axes=axes, gains=len(wins), regressions=len(losses),
                                           wins=wins, losses=losses)
            paired[arm][baseline] = comparisons
    return dict(plans_per_arm=len(ORDERS), matched_axes=3 * len(ORDERS), arms=totals, paired=paired)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--live", action="store_true")
    args = parser.parse_args()
    panel = bank(args.root)
    old, orders_sha = matrix(args.root / "orders", ORDERS, BASE, panel)
    raw = (args.root / "reserved/preparation.json").read_bytes()
    reports = preparation(raw)
    new, reserved_sha = matrix(args.root / "reserved", ORDERS, RESERVED, panel, reports)
    result = summarize({**old, **new})
    result["sha256"] = dict(orders=orders_sha, reserved=reserved_sha, monitor_compact=BANK,
                            preparation=digest(raw))
    # Shared preparation is reported once, outside the per-arm purchase counts.
    result["preparation"] = reports
    if args.live:
        live, live_sha = matrix(args.root / "reserved-live", WITNESSES, GUARDED, panel,
                                reference=new)
        live_preparation = args.root / "reserved-live/preparation.json"
        require(live_preparation.read_bytes() == raw, "different live preparation")
        result["sha256"]["reserved_live"] = live_sha
        result["live_matches"] = len(live)
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
