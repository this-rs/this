"""Reproduce the MMS electric-gradient experiments. No magnetic input to the estimator."""

import argparse
import csv
from contextlib import nullcontext
from pathlib import Path

import numpy as np
from bands import BANDS, HZ, SETS, segment
from prepare import verify_files
from spatial import frequency

# UTC day, burst tag, first UTC second, number of two-second windows.
EVENTS = [
    ("20151016", "130524", 47130, 60),
    ("20151104", "045734", 17860, 54),
    *(("20151104", *b) for bursts in SETS.values() for b in bursts),
    ("20151201", "005354", 3236, 30),
    ("20151201", "010044", 3646, 30),
    ("20160201", "192154", 69716, 30),
    ("20160201", "192354", 69836, 30),
    ("20160401", "163714", 59836, 30),
    ("20160401", "165004", 60606, 30),
]


def electrical(r, e):
    """Return affine curl, phase-slope contributions and linear map from slope to -curl."""
    g = np.linalg.pinv(r - r.mean(axis=1, keepdims=True))
    grad = np.einsum("ndj,nfjc->nfdc", g, e)
    raw = -1000 * (grad - grad.swapaxes(-1, -2))[:, :, [1, 2, 0], [2, 0, 1]]
    m = e.mean(axis=2)
    power = np.sum(abs(e) ** 2, axis=-1).mean(axis=2)
    assert np.isfinite(power).all() and (power > 0).all()
    omega = 2 * np.pi * HZ[None, :, None]
    slope = (grad * m[:, :, None].conj()).sum(axis=3).imag / (power[:, :, None] * omega)
    linear = 1000j * omega[:, :, :, None] * np.cross(m[:, :, None, :], np.eye(3)).swapaxes(-1, -2)
    return raw, slope, linear


def peak_counts(db):
    weights = np.zeros((len(db), len(HZ)), int)
    for i, window in enumerate(db):
        for j in range(4):
            hz = frequency(window[:, np.arange(4) != j])
            weights[i, int(2 * (hz - 1))] += 1
    return weights


def summarize(r, harmonic, db):
    raw, slope, linear = electrical(r, harmonic[:, :, :, :3])
    observed = harmonic[:, :, :, 3:].mean(axis=2)
    signals = np.concatenate([observed[:, :, :, None], raw[:, :, :, None], linear], axis=3)
    weights = peak_counts(db)
    for low, high in BANDS:
        bins = (HZ >= low) & (HZ < high)
        q = slope[:, bins].reshape(-1, 3)
        # Sum q and sum |q|² encode the complete variable part of the E-only loss.
        loss = [len(q), *q.sum(axis=0), np.sum(q * q)]
        for label, w in [
            ("all", np.ones_like(weights)),
            ("peak", weights),
            ("fixed", np.broadcast_to(HZ == 2, weights.shape)),
        ]:
            weight = w[:, bins]
            if not weight.any():
                continue
            x = signals[:, bins].reshape(-1, 5)
            gram = (x.conj().T @ (np.repeat(weight.ravel(), 3)[:, None] * x)).real
            yield [low, *loss, label, weight.sum(), *gram[np.triu_indices(5)]]


def edge_rows(day, tag, r, harmonic, weights):
    for i, j in zip(*np.nonzero(weights)):
        e = harmonic[i, j, :, :3]
        d = harmonic[i, j, :, 3:].mean(axis=0)
        yield [
            day,
            tag,
            i,
            HZ[j],
            weights[i, j],
            *r[i].flat,
            *e.real.flat,
            *e.imag.flat,
            *d.real,
            *d.imag,
        ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--download", action="store_true")
    parser.add_argument("--edges", type=Path, help="also export individual peak measurements")
    args = parser.parse_args()
    files = verify_files(args.cdf, args.download, "sha256-bands.json")
    files += verify_files(args.cdf, args.download, "sha256-gradient.json")
    extra = args.edges.open("w", newline="") if args.edges else nullcontext()
    with args.output.open("w", newline="") as stream, extra as edges:
        if edges is not None:
            peaks = csv.writer(edges, lineterminator="\n")
            peaks.writerow(
                [
                    "date",
                    "burst",
                    "window",
                    "hz",
                    "weight",
                    *(
                        f"{name}_{i}_{axis}"
                        for name in ("r_km", "E_re_mV_m", "E_im_mV_m")
                        for i in range(1, 5)
                        for axis in "xyz"
                    ),
                    *(f"dB_{p}_nT_s_{a}" for p in ("re", "im") for a in "xyz"),
                ]
            )
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(
            [
                "date",
                "burst",
                "valid",
                "low",
                "pairs",
                "qx",
                "qy",
                "qz",
                "q2",
                "support",
                "weight",
                *(f"g{i}{j}" for i, j in zip(*np.triu_indices(5))),
            ]
        )
        for day, tag, start, count in EVENTS:
            r, harmonic, valid, db = segment(files, day, tag, start, count)
            for record in summarize(r, harmonic, db):
                writer.writerow([day, tag, valid, *record])
            if edges is not None:
                peaks.writerows(edge_rows(day, tag, r, harmonic, peak_counts(db)))


if __name__ == "__main__":
    main()
