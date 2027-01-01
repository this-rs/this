"""Reconstruct the fresh campaign from its frozen packets and journal bytes.

No solver calls. The checker verifies projections, alternatives, receipt
bindings and accounting. It does not replay the native SAT proof checker or
the simulator, nor infer a structural refusal from an annotated amount.
"""
import argparse
from bisect import bisect_right
from hashlib import sha256
from itertools import product
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
AXES = ("brain", "3d", "game")
ORDERS = tuple(product(range(24), range(3), (False, True)))
ARMS = ("local", "safe6", "compact", "scoped", "informed")
GUARDED = ("safe6", "compact", "scoped")
COMPACT = ("compact", "scoped")
VERSIONS = ("refinement-reserve/1", "conditional-reserve/1")
SLICE = 1_000_000
# SHA-256 of concatenated inputs in AXES order, independent of any journal.
CASES = "0949719625065deced1aa849cffe0edc3a1e32113af842455657e5f8ecc73a3e"
PACKETS = "ac34f5046f7ee775edef61aba5314c7d6460849ec1ce8eeab88c9b5d8bd23414"


def require(condition, where):
    if not condition:
        raise ValueError(where)


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "duplicate JSON key")
    return obj


def decode(raw):
    return json.loads(raw, object_pairs_hook=unique)


def encode(value, ordered=False):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False,
                      sort_keys=not ordered, allow_nan=False).encode()


def match(actual, expected, where):
    # JSON booleans and floating-point values cannot stand for integer codes.
    require(encode(actual) == encode(expected), where)


def digest(raw):
    return sha256(raw).hexdigest()


def key(name):
    return dict(id=name, version=1)


def receipt(frame, spec):
    """Rust structs serialize in declaration order. JSON payload maps sort by key."""
    stamp = dict(object=key(frame["object"]), **{k: frame[k] for k in
                 ("context", "stream", "epoch", "capture", "tick", "hz")})
    payload = dict(input=frame["input"], readings=frame["readings"])
    origin = dict(stamp=stamp, schema=spec["schema"], digest=digest(encode(payload)))
    request = dict(instrument=spec["key"], parameter=0, parents=[])
    lineage = digest(encode([origin, spec["key"], 0, []], ordered=True))
    value = frame["readings"].get("value")
    reading = ({"Err": "missing frame channel"} if value is None else
               {"Ok": dict(value=value, uncertainty=0, kind="Measured")})
    binding = [[], origin, request, frame["tick"], reading, 1, lineage, spec]
    return dict(origin=origin, request=request, executed_at=frame["tick"], cost=1,
                reading=reading, lineage=lineage, proof=digest(encode(binding, ordered=True)))


def instrument(axis, magnitude):
    name = axis + (".magnitude" if magnitude else ".challenge")
    phenomenon, unit = {"brain": ("inclusive spending cap", "EUR cent"),
                        "3d": ("uptake at excess supply", "nL"),
                        "game": ("peak vertical excursion", "mm")}[axis]
    operator = "reserved magnitude" if magnitude else "inclusive threshold response"
    output = dict(phenomenon=phenomenon, unit=unit if magnitude else "bit", scale=1, resolution=1)
    return dict(key=key(name), schema=f"peer/{name}/1", domain=phenomenon,
                excludes="unmodelled physics, free dialogue and intervention",
                operator=operator + " / readings[value]", input_ports=[], output=output,
                parameter=[0, 0], uncertainty=0, kind="Measured", cost=1, max_age_ticks=0)


def panel(directory):
    for folder, ext, pin in (("cases", "json", CASES), ("packets", "jsonl", PACKETS)):
        raw = b"".join((HERE / folder / f"{axis}.{ext}").read_bytes() for axis in AXES)
        match(digest(raw), pin, f"changed {folder}")
    monitor = decode((directory / "monitor.json").read_bytes())
    match([monitor[k] for k in ("schema", "initial", "units_left", "steps_left")],
          ["this.monitor/1", [432, 0], 0, 0], "monitor budget")
    match([monitor[k] for k in ("diagnoses", "goals", "native_reports")],
          [[], [], []], "unexpected monitor conclusions")
    tools = [dict(access="allowed", contract=instrument(d, magnitude), effect="local-read")
             for d, magnitude in product(sorted(AXES), (False, True))]
    match(monitor["tools"], tools, "instrument contracts")
    require(len(monitor["receipts"]) == len(monitor["rows"]) == 432, "receipt grid")
    cases, samples, gates, references = {}, {}, {}, []
    for axis in AXES:
        cases[axis] = decode((HERE / "cases" / f"{axis}.json").read_bytes())
        lines = (HERE / "packets" / f"{axis}.jsonl").read_bytes().splitlines()
        require(len(lines) == 144 and len(cases[axis]) == 24, axis)
        for n, line in enumerate(lines):
            case, probe = divmod(n, 6)
            packet = decode(line)
            frame, oracle = packet["frame"], packet["oracle"]
            name = f"{axis}/fresh-{case}-{probe}"
            match([frame[k] for k in ("object", "stream", "version", "epoch")],
                  [name, name, 1, 1], name)
            spec = instrument(axis, probe == 4)
            r = receipt(frame, spec)
            idx = AXES.index(axis) * 144 + n
            match(monitor["receipts"][idx], r, f"receipt {name}")
            row = monitor["rows"][idx]
            value = frame["readings"].get("value")
            missing = value is None
            match(frame["readings"], {} if missing else {"value": oracle}, f"conflict {name}")
            match(row, dict(receipt=idx, object=name, origin=r["origin"], cost=1, proof=r["proof"],
                            value=value, status="Refused" if missing else "Measured",
                            interval=None if missing else [str(value)]*2, decision="Hold", epoch=1,
                            goal=None, instrument=spec["key"]["id"], revision=1, version=1,
                            tick=frame["tick"], uncertainty=0, unit=spec["output"]["unit"],
                            reason="missing frame channel" if missing else ""), f"monitor row {name}")
            if axis == "brain":
                raw = frame["input"]
                gate = raw["gate"]
                require(type(gate["numeric"]) is int and gate["numeric"] in (0, 1)
                        and (gate["numeric"] or missing), f"gate {name}")
                match(gate, dict(prefix=raw["prefix"], numeric=gate["numeric"],
                                 version="brain/prior-budget/1"), f"gate {name}")
                match(gate, gates.setdefault(case, gate), f"changing gate {name}")
            else:
                require(not missing, f"missing physical reading {name}")
            if not missing:
                ref = dict(source=key(f"external-{axis}"), origin=r["origin"],
                           request=r["request"], output=spec["output"], interval=[oracle, oracle])
                references.append(dict(receipt=idx, agrees=True, reference=ref))
            samples[axis, case, probe] = value, r["proof"]
        for i, grid in enumerate(cases[axis]):
            number = samples[axis, i, 4][0]
            for p, cut in zip((0, 1, 2, 3, 5), grid["cuts"] + [grid["novel"]]):
                match(samples[axis, i, p][0], None if number is None else int(number >= cut),
                      f"ordinal disagreement {axis}/{i}/{p}")
    match(monitor["references"], references, "independent references")
    clocks = [[r["origin"], r["executed_at"]] for r in monitor["receipts"]]
    require(sorted(map(encode, monitor["clocks"])) == sorted(map(encode, clocks)), "clocks")
    blocked = {i for i, gate in gates.items() if not gate["numeric"]}
    return cases, samples, blocked, digest(encode(monitor))


def preparation(raw, versions=VERSIONS, worlds=275):
    reports = decode(raw)
    require(len(reports) == 6 * len(versions), "preparation size")
    pins = set()
    for i, r in enumerate(reports):
        version = versions[i % len(versions)]
        match([r[k] for k in ("version", "reference", "worlds", "fallible", "matched")],
              [version, 6, worlds, "brain", None if version == VERSIONS[0] else 6],
              f"preparation {i}")
        require(re.fullmatch("[0-9a-f]{64}", r["pin"]) and r["pin"] not in pins, f"pin {i}")
        pins.add(r["pin"])
        require(all(type(v) is int and v >= 0 for v in r["preparation"].values()), "work")
    return reports


def layout(case, rotation, reverse, arm):
    domains = AXES[rotation:] + AXES[:rotation]
    if reverse:
        domains = domains[::-1]
    probes = [(d, p) for p in (reversed(range(4)) if reverse else range(4)) for d in domains]
    return domains, probes, f"{arm}-{case}-{int(reverse)}-{'-'.join(domains)}"


def experiment(domains, case, axis, p):
    values = range(5) if p == 4 else (int(k > p) for k in range(5))
    return dict(factor=domains.index(axis), context=f"{axis}/fresh-{case}-{p}",
                cost=1, predictions=list(map(str, values)))


def partition(models, cut):
    bins = {}
    for value in models:
        bins.setdefault(str(int(value > cut)), []).append(value)
    return [[[bit], group] for bit, group in sorted(bins.items())]


def projection(entry, prior, cut, value, reads, where):
    groups = partition(prior, cut)
    k = next((i for i, (code, _) in enumerate(groups) if code == [str(value)]), None)
    require(k is not None, f"impossible projection {where}")
    after = groups[k][1]
    cert = entry["projection"]
    match(cert["evidence"]["classes"], groups, f"quotient {where}")
    match(cert["plan"]["selected"], [k], f"projection {where}")
    expected = [prior, after, sorted(set(prior) - set(after)), reads, [],
                "NeedsReview" if len(after) == 1 else "Explore"]
    match([entry[k] for k in ("before", "after", "refuted", "depends", "invalidated", "reuse")],
          expected, f"survivors {where}")
    return after


def worlds(report):
    # Enumerate the contract, independently of any simulator reading.
    modes = ["available", "transient", "down"]
    if report["worlds"] == 300:
        modes.append("certified")
    return [(b, d, g, mode) for mode in modes
            for b in (range(5) if mode in ("available", "transient") else [None])
            for d, g in product(range(5), repeat=2)]


def branch(point, axis, cut, first):
    if axis == "brain":
        if point[3] == "certified":
            return 3
        if point[3] == "down" or (point[3] == "transient" and first):
            return 2
    return int(point[AXES.index(axis)] > cut)


def reserve(candidate, report, remaining, counts, where):
    proof = candidate["allocation"]["reserve"]
    branches = proof["branches"]
    match([0 if b is None else b["worlds"] for b in branches], counts, f"branches {where}")
    requirements = [b["need"] for b in branches if b is not None]
    need = None if None in requirements else 1 + max(requirements)
    match(proof["need"], need, f"continuation depth {where}")
    if remaining == 6:
        match(proof["optimum"], report["best"][6], f"root score {where}")
    require(need is None or (type(need) is int and need > 0), where)
    margin = None if need is None else remaining - need
    allowed = proof["score"] == proof["optimum"]
    match([proof[k] for k in ("version", "remaining", "margin", "admissible")],
          [report["version"], remaining, margin, allowed], f"reserve {where}")
    require(not allowed or (margin is not None and margin >= 0), f"nonviable choice {where}")
    return allowed


def selection(choice, cert, unused, probes, states, report, remaining, gains, possible, where):
    # The acquisition slot is a local pool index, distinct from the stable probe ID.
    alternatives = choice["alternatives"]
    pool, excluded = alternatives["pool"], alternatives.get("excluded", [])
    ids = [c["probe"] for c in pool + excluded]
    match(sorted(ids), sorted(unused), f"candidate coverage {where}")
    banned = []
    optimum = None
    for i, c in enumerate(pool + excluded):
        axis, cut = probes[c["probe"]]
        sizes = [len(v) for _, v in partition(states[axis]["live"], cut)]
        n = sum(sizes)
        match([c[k] for k in ("n", "worst", "separated")],
              [n, max(sizes), n * n - sum(x*x for x in sizes)], f"partition {where}")
        methods = ["Refute"] if len(sizes) == 1 else ["Diversify"]
        if len(sizes) > 1:
            if min(sizes) == 1:
                methods.append("Refute")
            if n < 5:
                methods.append("Refine")
        match(c["methods"], methods, f"operators {where}")
        cost = 1000 * max(sizes) // n + 100 * sum(x*x for x in sizes) // (n*n) + 1
        if report is not None:
            allocation = c["allocation"]
            credit = c.get("credit")
            penalty = 21
            if credit is not None:
                require(credit["trials"] == credit["units"] > 0, f"price {where}")
                penalty = 20 - credit["gain"] // credit["units"]
                match(credit["penalty"], penalty, f"credit {where}")
                require(0 <= penalty <= 20, f"credit range {where}")
            cost = cost*22 + penalty + 50000*int(allocation["parked"])
            counts = [0] * (4 if report["worlds"] == 300 else 3)
            for point in possible:
                counts[branch(point, axis, cut, states["brain"]["search"] == 0)] += 1
            allowed = reserve(c, report, remaining, counts, where)
            current = allocation["reserve"]["optimum"]
            if i == 0:
                optimum = current
            match(current, optimum, f"candidate objective {where}")
            if report["version"] != VERSIONS[0]:
                require(allowed == (i < len(pool)), f"compaction {where}")
            elif not allowed:
                banned.append([[2, i]])
        match(c["cost"], cost, f"score {where}")
    if report is None or report["version"] == VERSIONS[0]:
        require(not excluded, f"unexpected exclusion {where}")
    plan = cert["plan"]
    a, b, k = plan["selected"]
    left, right = alternatives["operators"]
    names = [name for name in ("Diversify", "Refute", "Refine")
             if any(name in c["methods"] for c in pool)]

    def price(name):
        samples = gains.get(name, [])
        penalty = 20 - sum(samples) // len(samples) if samples else 10
        return penalty * (22 if report else 1)

    match(left, [[name + "_v1", price(name)] for name in names], f"operator prices {where}")
    match(right, left + [["pass_v1", 264 if report else 12]], where)
    forbidden = [[[slot, u], [2, j]] for slot in (0, 1) for u, m in enumerate(names)
                 for j, c in enumerate(pool) if m not in c["methods"]]
    forbidden += [[[0, j], [1, j]] for j in range(len(names))]
    match(sorted(alternatives["forbidden"]), sorted(forbidden + banned), f"prohibited choices {where}")
    require(all(type(j) is int and 0 <= j < len(xs) for j, xs in ((a, left), (b, right), (k, pool))),
            f"selected index {where}")
    match(pool[k]["probe"], choice["probe"], f"selected probe {where}")
    methods = [left[a][0][:-3], right[b][0][:-3]]
    match(choice["methods"], [m for m in methods if m != "pass"], f"methods {where}")
    # Exhaust the tiny assignment product using method compatibility directly.
    costs = {}
    for j, c in enumerate(pool):
        if [[2, j]] in banned:
            continue
        for u, (m, x) in enumerate(left):
            for v, (l, y) in enumerate(right):
                if m != l and m[:-3] in c["methods"] and (l == "pass_v1" or l[:-3] in c["methods"]):
                    costs[u, v, j] = x + y + c["cost"]
    require((a, b, k) in costs, f"forbidden plan {where}")
    match([plan["cost"], plan["bound"], costs[a, b, k]], [min(costs.values())] * 3, where)


def forecast(cuts, novel, live):
    # Require consensus over the whole numeric interval of every live class.
    if all(k > 0 and cuts[k-1] >= novel for k in live):
        return 1
    if all(k < 4 and cuts[k] <= novel for k in live):
        return 0
    return None


def refusal(entry, source, scoped, certified, where):
    match(entry["source"], source, f"refusal {where}")
    wide = scoped and certified
    if wide:
        require(entry.get("factor_wide") is True, f"missing structural proof {where}")
    else:
        require("factor_wide" not in entry, f"unwarranted structural proof {where}")
    return wide


def replay(directory, identity, row, bank, report, prefixes, scoped):
    cases, samples, blocked, bank_hash = bank
    case, rotation, reverse, arm = identity
    domains, probes, slug = layout(*identity)
    shift, brain = divmod(case, 24)
    index = dict(brain=brain, **{"3d": (brain + shift) % 24}, game=(brain + 2*shift) % 24)
    raw = (directory / f"{slug}.json").read_bytes()
    match(digest(raw), row["journal"], f"checkpoint {slug}")
    log = decode(raw)
    if report is not None:
        match(log["schema"], 2, slug)
        match(log["transfer"], dict(steps=list(range(6)), reserve=report["version"],
                                    sources=[report["pin"]]), slug)
    else:
        require(log["schema"] == 1 and "transfer" not in log, slug)
    factors = [dict(id=d, scope="Parameter", models=[f"crossings-{k}" for k in range(5)])
               for d in domains]
    study = dict(objective=f"fresh/1/{slug}/{bank_hash}", revision=1, policy="Adaptive",
                 factors=factors, pool=[experiment(domains, index[d], d, p) for d, p in probes],
                 grafts=[], units=6, steps=12*SLICE, slice=SLICE, **{"lambda": 1})
    match(log["study"], study, f"study {slug}")
    states = {d: dict(live=list(range(5)), steps=0, checks=0, search=0, refusals=0, conflicts=0)
              for d in domains}
    reads = {d: [] for d in domains}
    require(len(row["plan"]) == 6, f"budget {slug}")
    history = ()
    gains = {}
    possible = worlds(report) if report else []
    # Each informed variant must also agree with its blind twin until a paid
    # acquisition actually delivered a scoped refusal.
    policy = {"scoped": "compact", "informed": "local"}.get(arm, arm)
    unused = set(range(12))
    for step, label in enumerate(row["plan"]):
        where = f"{slug}/{step}"
        event = log["events"][step]
        require(len(event) == 1, where)
        tag, e = next(iter(event.items()))
        choice = e["selection"] if tag == "Refused" else e
        idx = choice["probe"]
        require(type(idx) is int and idx in unused, f"repeated probe {where}")
        d, p = probes[idx]
        out = states[d]
        match([label, e["cost"]], [f"{d}/{p}", 1], where)
        node = (rotation, reverse, policy, history)
        require(prefixes.setdefault(node, idx) == idx, f"anticipation {where}")
        value, source = samples[d, index[d], p]
        wide = False
        if value is None:
            require(tag == "Refused", f"refusal {where}")
            wide = refusal(e, source, scoped, d == "brain" and brain in blocked, where)
            work = [choice["certificate"]]
        else:
            require(tag == "Acquire", where)
            match(e["sample"], dict(source=source, value=str(value)), f"sample {where}")
            work = [e["selection"], e["projection"]]
        selection(choice, work[0], unused, probes, states, report, 6-step, gains, possible, where)
        if report:
            answer = value if value is not None else (3 if wide and report["worlds"] == 300 else 2)
            possible = [s for s in possible if branch(s, d, p, out["search"] == 0) == answer
                        and not (wide and s[3] == "transient")]
            require(possible, f"unsupported profile {where}")
        out["search"] += 1
        out["refusals"] += value is None
        unused.remove(idx)
        if wide:
            unused = {i for i in unused if probes[i][0] != d}
        history += ((idx, value, wide),)
        if value is not None:
            out["live"] = projection(e, out["live"], p, value, reads[d], where)
            reads[d].append(step)
            for name in e["methods"]:
                gains.setdefault(name, []).append(20 * len(e["refuted"]) // len(e["before"]))
        for cert in work:
            for field in ("steps", "checks"):
                require(type(cert[field]) is int and 0 <= cert[field] <= SLICE, f"work {where}")
                out[field] += cert[field]

    reviews = []
    for d, out in states.items():
        cuts, novel = (cases[d][index[d]][k] for k in ("cuts", "novel"))
        numeric, source = samples[d, index[d], 4]
        observed, proof = samples[d, index[d], 5]
        live = out["live"]
        truth = None if numeric is None else bisect_right(cuts, numeric)
        predicted = live[0] if len(live) == 1 else None
        if predicted is not None and truth is not None:
            require(predicted == truth, f"contradiction {slug}/{d}")
            reviews.append({"Review": dict(test=experiment(domains, index[d], d, 4),
                                           sample=dict(source=source, value=str(truth)),
                                           depends=reads[d], accepted=True, affected=[])})
        out["class"] = predicted
        out["refusals"] += (numeric is None) + (observed is None)
        out.update(truth=truth, qualified=predicted is not None and truth == predicted,
                   forecast=forecast(cuts, novel, live), observed=observed, verification=[source, proof])
    match(log["events"][6:], reviews, f"audit {slug}")
    match(row["outcomes"], states, f"outcomes {slug}")
    for field in ("steps", "checks"):
        match(row[field], sum(o[field] for o in states.values()), f"{field} {slug}")
    match([row["remaining"], row["spent"]], [[0, 0], 12], f"cost {slug}")


def summarize(runs, arms=ARMS, baselines=("local", "informed")):
    totals, passed, live = {}, {}, {}
    points = tuple(product(ORDERS, AXES))
    for arm in arms:
        rows = [runs[(*order, arm)] for order in ORDERS]
        outcomes = {(order, d): row["outcomes"][d] for row, order in zip(rows, ORDERS) for d in AXES}
        live[arm] = {point: set(o["live"]) for point, o in outcomes.items()}
        costs = {k: sum(o[k] for o in outcomes.values()) for k in ("refusals", "search", "steps",
                                                                     "checks", "conflicts")}
        costs.update(audits=len(rows)*6, spent=sum(r["spent"] for r in rows),
                     reserved_steps=len(rows)*12*SLICE)
        costs["audit_refusals"] = sum((o["truth"] is None) + (o["observed"] is None)
                                      for o in outcomes.values())
        costs["search_refusals"] = costs["refusals"] - costs["audit_refusals"]
        scores = {}
        for metric, answer, target in (("class", "class", "truth"), ("novel", "forecast", "observed")):
            correct = {p for p, o in outcomes.items() if o[target] is not None and o[answer] == o[target]}
            passed[arm, metric] = correct
            missing = sum(o[target] is None for o in outcomes.values())
            abstained = sum(o[target] is not None and o[answer] is None for o in outcomes.values())
            scores[metric] = dict(correct=len(correct), unavailable=missing, abstained=abstained,
                                  wrong=len(points)-missing-abstained-len(correct),
                                  by_axis={d: sum(a == d for _, a in correct) for d in AXES})
        totals[arm] = dict(costs=costs, scores=scores)

    def labels(pairs):
        return sorted([d, *order] for order, d in pairs)

    comparisons = {}
    for arm in arms:
        comparisons[arm] = {}
        for baseline in baselines:
            if arm == baseline:
                continue
            delta = {"lost_information": labels(p for p in points if not live[arm][p] <= live[baseline][p]),
                     "strict_subsets": sum(live[arm][p] < live[baseline][p] for p in points)}
            for metric in ("class", "novel"):
                a, b = passed[arm, metric], passed[baseline, metric]
                wins, losses = a - b, b - a
                counts = {d: dict(wins=sum(axis == d for _, axis in wins),
                                  losses=sum(axis == d for _, axis in losses)) for d in AXES}
                delta[metric] = dict(wins=labels(wins), losses=labels(losses), by_axis=counts,
                                     net=len(a)-len(b), won=len(wins), lost=len(losses))
            comparisons[arm][baseline] = delta
        if arm in GUARDED:
            delta = comparisons[arm]["local"]
            delta["criterion"] = bool(delta["class"]["wins"] and not delta["lost_information"]
                                      and not delta["class"]["losses"] and not delta["novel"]["losses"])
    return dict(plans_per_arm=len(ORDERS), matched_axes=len(points), arms=totals, paired=comparisons)


def recovery(directory, runs, blocked, arm="scoped"):
    case = min(blocked)
    identity = (case, 1, False, arm)
    _, probes, slug = layout(*identity)
    raw = (directory / f"{slug}.json").read_bytes()
    prefix = decode(raw)
    prefix["events"] = prefix["events"][:3]
    prefix["transfer"]["steps"] = [0, 1, 2]
    row = runs[identity]
    indices = [next(i for i, (d, p) in enumerate(probes) if f"{d}/{p}" == label)
               for label in row["plan"]]
    record = decode((directory / f"recovery-{directory.name}.json").read_bytes())
    match(record, dict(trial=slug, before=indices[:3], after=indices[3:],
                       prefix=digest(encode(prefix, ordered=True)), head=digest(raw),
                       bytes=len(raw), durable_revisions=2, prefix_remaining=[3, 6*SLICE],
                       remaining=[0, 0], unguarded_rejected=True, outcome=row), "recovery")
    return {k: v for k, v in record.items() if k != "outcome"}


def live_replay(control, runs, reports, arms):
    live = control.with_name(control.name + "-live")
    require((live / "monitor.json").read_bytes() == (control / "monitor.json").read_bytes(),
            "live monitor")
    direct = [r for i, r in enumerate(reports) if (i // (len(reports) // 6)) % 2 == 0]
    match(decode((live / "preparation.json").read_bytes()), direct, "live preparation")
    expected = {(i, i % 3, False, arm) for i in range(24) for arm in arms}
    raw = (live / "runs.jsonl").read_bytes()
    for line in raw.splitlines():
        row = decode(line)
        identity = tuple(row[k] for k in ("case", "rotation", "reverse", "arm"))
        require(identity in expected, f"unexpected live trial {identity}")
        expected.remove(identity)
        match(row, runs[identity], f"live result {identity}")
        filename = layout(*identity)[2] + ".json"
        require((live / filename).read_bytes() == (control / filename).read_bytes(),
                f"live journal {identity}")
    require(not expected, "incomplete live replay")
    return dict(plans=len(raw.splitlines()), sha256=digest(raw))


def trials(directory, bank, reports, arms, guarded, scoped, orders=ORDERS):
    expected = {(*order, a) for order in orders for a in arms}
    runs, prefixes = {}, {}
    lines = (directory / "runs.jsonl").read_bytes()
    for line in lines.splitlines():
        row = decode(line)
        identity = tuple(row[k] for k in ("case", "rotation", "reverse", "arm"))
        require(tuple(map(type, identity)) == (int, int, bool, str)
                and identity in expected and identity not in runs, f"invalid trial {identity}")
        _, rotation, reverse, arm = identity
        start = (2 * rotation + int(reverse)) * (len(reports) // 6)
        report = reports[start + guarded[arm]] if arm in guarded else None
        replay(directory, identity, row, bank, report, prefixes, arm in scoped)
        runs[identity] = row
    require(runs.keys() == expected, "incomplete run matrix")
    return runs, digest(lines)


def verify(root, live=False):
    directory = root / "fresh"
    bank = panel(directory)
    raw = (directory / "preparation.json").read_bytes()
    reports = preparation(raw)
    guarded = {arm: int(arm in COMPACT) for arm in GUARDED}
    runs, run_hash = trials(directory, bank, reports, ARMS, guarded, ("scoped", "informed"))
    result = summarize(runs)
    cases, _, blocked, monitor = bank
    result.update(preparation=reports, recovery=recovery(directory, runs, blocked),
                  absent_numeric_gate=sorted(blocked),
                  blocked_with_annotation=sorted(i for i in blocked if cases["brain"][i]["cap"] is not None),
                  sha256=dict(cases=CASES, packets=PACKETS, monitor=monitor,
                              preparation=digest(raw), runs=run_hash))
    if live:
        result["live"] = live_replay(directory, runs, reports, ("local", "scoped"))
    return result, runs


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--live", action="store_true")
    args = parser.parse_args()
    try:
        report, _ = verify(args.root, args.live)
        print(json.dumps(report, sort_keys=True, indent=2))
    except (OSError, KeyError, TypeError, IndexError, ValueError) as error:
        sys.exit(f"invalid campaign: {error}")
