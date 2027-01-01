"""Time-scale sensitivity, 16 October 2015 MMS four-probe burst. No fitted parameters.

python3 -B integration.py CDF_DIR [--out integration.csv] [--download]
The fixed_1200 rows supply the independent references in current.rs.
"""

import argparse
import csv
from pathlib import Path

import cdflib
import numpy as np
from current import flux
from prepare import CHARGE, EVENTS, compare, spacecraft, verify_files


def load(root, download):
    start, seconds, manifest, pos = EVENTS["20151016"]
    origin = cdflib.cdfepoch.compute_tt2000([*start.timetuple()[:6], 0, 0, 0])
    files = verify_files(root, download, manifest)
    edges = np.arange(0, seconds * 1000 + 1, 150) / 1000
    probes = []
    for sc in ("mms1", "mms2", "mms3", "mms4"):
        probe = spacecraft(files, sc, edges, origin, pos)
        probe["fi"] = flux(files, sc, "dis", edges, origin)
        probe["fe"] = flux(files, sc, "des", edges, origin)
        probes.append(probe)
    data, metrics = compare(probes)
    # Anchor support on the original UTC grid of 300 ms observations.
    full, fields = (metrics[k].reshape(-1, 2).all(1) for k in ("full", "fields_ok"))
    if (full.sum(), fields.sum()) != (254, 313):
        raise ValueError("Unexpected 300 ms support")
    return data, full, fields


def blocks(mask, length=None, anchor="start"):
    """Anchor on the first or last valid interval of each run, or on UTC grid."""
    boundaries = np.flatnonzero(np.diff(np.r_[False, mask, False])).reshape(-1, 2)
    for start, end in boundaries:
        if length is None:
            yield 2 * start, 2 * end
        else:
            if anchor == "end":
                start += (end - start) % length
            if anchor == "utc":
                start += (-start) % length
            for j in range(start, end - length + 1, length):
                yield 2 * j, 2 * (j + length)


def partition(runs, step):
    intervals = [(k, min(k + step, b)) for a, b in runs for k in range(a, b, step)]
    before = np.concatenate([np.arange(a, b) for a, b in runs])
    after = np.concatenate([np.arange(a, b) for a, b in intervals])
    np.testing.assert_array_equal(before, after)
    return np.array(intervals).T


def stats(lhs, rhs, weights):
    # Vector RMS with duration weights; a shorter terminal interval carries less weight.
    def dot(u, v):
        return np.average((u * v).sum(axis=1), weights=weights)

    def norm(u):
        return np.sqrt(dot(u, u))

    resid = norm(lhs - rhs)
    return {
        "reference_rms": norm(lhs),
        "prediction_rms": norm(rhs),
        "error_rms": resid,
        "ratio": resid / norm(lhs),
        "cosine": dot(lhs, rhs) / (norm(lhs) * norm(rhs)),
        "reversed_rms": norm(lhs + rhs),
    }


def evaluate(data, support, runs, step, field_only):
    left, right = partition(runs, step)
    count = right - left
    if support.startswith("fixed") and not (count == step).all():
        raise ValueError("Partial block on fixed support")

    # Exact time average of contiguous equal-width primitives. Taking the mean
    # of 150 ms endpoint differences is the full interval endpoint derivative.
    def pool(x):
        return np.stack([x[a:b].mean(axis=0) for a, b in zip(left, right, strict=True)])

    d = {k: pool(x) for k, x in data.items() if not k.endswith("_ok")}
    for k in ("fields_ok", "fpi_ok"):
        d[k] = np.stack([data[k][a:b].all(axis=0) for a, b in zip(left, right, strict=True)])
    _, m = compare([{k: x[:, i] for k, x in d.items()} for i in range(4)])
    valid = m["fields_ok"] if field_only else m["full"]
    if not valid.all():
        raise ValueError("A gap or quality cut was crossed")

    def record(name, lhs, rhs):
        return dict(
            support=support,
            target_ms=step * 150,
            duration_ms=count.sum() * 150,
            n=len(count),
            n_short=(count < step).sum(),
            exact_duration_ms=count[count == step].sum() * 150,
            model=name,
            **stats(lhs, rhs, count),
        )

    yield record("Faraday", m["db"], m["faraday"])
    if field_only:
        return
    jc, disp = m["j_curl"], m["j_disp"]
    yield record("Ampere_raw", jc, m["j_fpi"] + disp)
    ni, ne = d["n_i"][..., None], d["n_e"][..., None]
    if not (np.all(ni > 0) and np.all(ne > 0)):
        raise ValueError("Invalid FPI density")
    np.testing.assert_allclose(CHARGE * 1e18 * (d["fi"] - d["fe"]), d["j"], atol=1e-10)
    du = d["fi"] / ni - d["fe"] / ne
    for name, density in (("ne", ne), ("ni", ni), ("mean", (ne + ni) / 2)):
        jq = CHARGE * 1e18 * (density * du).mean(axis=1)
        yield record("Ampere_" + name, jc, jq + disp)

    # Sensitivity to the order of time averaging and nonlinear closure.
    def atom(a, b):
        ne = data["n_e"][a:b, :, None]
        ni = data["n_i"][a:b, :, None]
        return (ne / ni * data["fi"][a:b] - data["fe"][a:b]).mean(axis=(0, 1))

    prior = np.stack([atom(a, b) for a, b in zip(left, right, strict=True)])
    yield record("Ampere_ne_first", jc, CHARGE * 1e18 * prior + disp)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("--out", type=Path, default=Path("integration.csv"))
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    data, full, fields = load(args.cdf, args.download)
    rows = []
    for label, mask, length, steps in (
        ("fixed_1200", full, 4, [1, 2, 4, 8]),
        ("fixed_3600", full, 12, [1, 2, 3, 4, 6, 8, 12, 24]),
        ("all_254", full, None, [1, 2, 4, 8, 12, 24]),
        ("fields_313", fields, None, [1, 2, 4, 8, 12, 24]),
    ):
        anchors = ("start", "end", "utc") if length else ("start",)
        for anchor in anchors:
            name = label if anchor == "start" else f"{label}_{anchor}"
            runs = list(blocks(mask, length, anchor))
            if not runs:
                # No complete 3.6 s window survives at the event-origin phase.
                continue
            for step in steps:
                rows.extend(evaluate(data, name, runs, step, mask is fields))
            # The 1.2 s UTC grid nests exactly within five contiguous 24 s periods.
            if name == "fixed_1200_utc":
                for i in range(5):
                    portion = [(a, b) for a, b in runs if 160 * i <= a < b <= 160 * (i + 1)]
                    if not portion:
                        continue
                    for step in (2, 8):
                        rows.extend(evaluate(data, f"{name}_block{i + 1}", portion, step, False))
    lookup = {(r["support"], r["target_ms"], r["model"]): r for r in rows}
    for model, target in (("Ampere_raw", 0.47035583), ("Ampere_ne", 0.33311751)):
        np.testing.assert_allclose(lookup["all_254", 300, model]["ratio"], target, atol=1e-7)
    np.testing.assert_allclose(lookup["fields_313", 300, "Faraday"]["ratio"], 23.084495, atol=1e-5)
    for row in rows:
        key = row["support"], 300, row["model"]
        row["error_change_vs_300ms"] = row["error_rms"] - lookup[key]["error_rms"]
        row["ratio_change_vs_300ms"] = row["ratio"] - lookup[key]["ratio"]
    with args.out.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        for row in rows:
            writer.writerow({k: f"{v:.8g}" if isinstance(v, float) else v for k, v in row.items()})


if __name__ == "__main__":
    main()
