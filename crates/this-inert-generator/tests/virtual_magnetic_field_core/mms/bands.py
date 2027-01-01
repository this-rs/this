"""Rebuild sufficient statistics for all 59 Fourier bins, without selecting on B."""

import argparse
import csv
from pathlib import Path

import cdflib
import numpy as np
from faraday import STEPS, electric
from prepare import fields, verify_files
from spatial import FS, GROUPS, HANN, HOLDOUT, N, T

# MMS2 EDP starts 6.42 ms after 06:13:04. Start one FGM time step later.
SETS = {
    "train": GROUPS["independent"],
    "transfer": HOLDOUT["transfer"],
    "control": [("061300", 22384 + 1 / FS, 19), ("062014", 22816, 43), ("062714", 23236, 28)],
}
HZ = np.arange(2, 61) * 0.5
BANDS = [(1, 2), (2, 4), (4, 8), (8, 16), (16, 31)]


def project(files, tag, start, count):
    r, h, valid, _ = segment(files, "20151104", tag, start, count)
    return r, h, valid


def segment(files, date, tag, start, count):
    day = [int(date[:4]), int(date[4:6]), int(date[6:])]
    origin = cdflib.cdfepoch.compute_tt2000([*day, 0, 0, 0, 0, 0, 0])
    sources = [f for f in files if date in f.name and ("_mec_" in f.name or date + tag in f.name)]
    edges = start + np.arange(N * count + 1) / FS
    probes = [fields(sources, f"mms{i}", edges, origin, "mec") for i in range(1, 5)]

    def read(key):
        return np.stack([s[key] for s in probes], axis=1)

    mask = read("fields_ok").all(axis=1).reshape(count, N)
    r = read("pos").reshape(count, N, 4, 3).mean(axis=1)
    if (
        not read("magnetic_ok").all()
        or mask.sum(axis=1).min() < 3
        or np.linalg.cond(r - r.mean(axis=1, keepdims=True)).max() >= 3
    ):
        raise ValueError(f"Unusable interval in {tag}")
    w = mask * HANN
    w /= w.sum(axis=1, keepdims=True)
    phase = np.exp(-2j * np.pi * HZ[:, None] * T)
    kernel = 2 * w[:, None, :] * (phase[None, :, :] - (w @ phase.T)[:, :, None])
    data = np.concatenate([read("e"), read("db")], axis=-1).reshape(count, N, 24)
    harmonic = (kernel @ data).reshape(count, len(HZ), 4, 6)
    return r, harmonic, mask.sum(), read("db").reshape(count, N, 4, 3)


def moments(r, harmonic):
    hz = np.tile(HZ, len(r))
    raw, basis, _ = electric(
        np.repeat(r, len(HZ), axis=0), harmonic[:, :, :, :3].reshape(-1, 4, 3), hz
    )
    d = harmonic[:, :, :, 3:].mean(axis=2).reshape(-1, 3)
    # Store real inner products of D, raw curl and the three scaled basis vectors.
    # This preserves the entire squared-error function of the three coefficients.
    signals = np.concatenate([d[:, :, None], raw[:, :, None], basis * STEPS], axis=2)
    for low, high in BANDS:
        x = signals[(hz >= low) & (hz < high)].reshape(-1, 5)
        gram = (x.conj().T @ x).real
        yield [low, len(x) // 3, *gram[np.triu_indices(5)]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    files = verify_files(args.cdf, args.download, "sha256-bands.json")
    with args.output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(
            [
                "group",
                "burst",
                "valid",
                "low_hz",
                "pairs",
                *(f"g{i}{j}" for i, j in zip(*np.triu_indices(5))),
            ]
        )
        for group, bursts in SETS.items():
            for tag, start, count in bursts:
                r, h, valid = project(files, tag, start, count)
                for row in moments(r, h):
                    writer.writerow([group, tag, valid, *row])


if __name__ == "__main__":
    main()
