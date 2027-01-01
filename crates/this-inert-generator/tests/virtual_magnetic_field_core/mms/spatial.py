"""Rebuild the four-probe prediction table on the 4 November 2015 MMS measurements."""

import argparse
import csv
from datetime import timedelta
from pathlib import Path

import cdflib
import numpy as np
from prepare import fields, verify_files

# Burst tag, first even UTC second of interest, number of 2 s windows.
# The seven final bursts are separate from both sets of selected peaks.
GROUPS = {
    "historical": [
        ("050214", 18192, 1),
        ("043404", 16506, 1),
        ("043824", 16736, 1),
        ("061134", 22318, 1),
        ("080514", 29182, 1),
    ],
    "fresh": [
        ("071414", 26092, 1),
        ("044324", 17020, 1),
        ("060554", 21984, 1),
        ("062914", 23414, 1),
        ("042104", 15684, 1),
    ],
    "independent": [
        ("071904", 26346, 33),
        ("072604", 26766, 23),
        ("072714", 26836, 38),
        ("073744", 27466, 43),
        ("074814", 28096, 48),
        ("075604", 28566, 28),
        ("075844", 28726, 33),
    ],
}
# All other bursts in the 05 UTC hour after excluding the historical 05:02 case.
HOLDOUT = {
    "transfer": [
        ("050654", 18416, 38),
        ("051134", 18696, 43),
        ("051554", 18956, 38),
        ("052104", 19266, 23),
        ("052804", 19686, 33),
        ("053054", 19856, 33),
        ("054124", 20486, 43),
    ],
}
FS = 128
N = FS * 2
HANN = np.hanning(N)
T = (np.arange(N) + 0.5) / FS


def frequency(db):
    """Dominant 1–30 Hz bin on the three training probes. Remove an affine trend."""
    signal = db.mean(axis=1)
    t = T - T.mean()
    slope = (t @ signal) / (t @ t)
    trend = signal.mean(axis=0) + t[:, None] * slope
    spectrum = np.fft.rfft((signal - trend) * HANN[:, None], axis=0)
    return (np.linalg.norm(spectrum[2:61], axis=1).argmax() + 2) / 2


def reduce_burst(files, group, tag, start, count):
    origin = cdflib.cdfepoch.compute_tt2000([2015, 11, 4, 0, 0, 0, 0, 0, 0])
    sources = [f for f in files if "_mec_" in f.name or "20151104" + tag in f.name]
    edges = start + np.arange(N * count + 1) / FS
    probes = [fields(sources, f"mms{i}", edges, origin, "mec") for i in range(1, 5)]
    for j in range(count):
        span = slice(j * N, (j + 1) * N)

        def block(key, span=span):
            return np.stack([d[key][span] for d in probes], axis=1)

        mask = block("fields_ok").all(axis=1)
        r = block("pos").mean(axis=0)
        if (
            not block("magnetic_ok").all()
            or mask.sum() < 3
            or np.linalg.cond(r - r.mean(axis=0)) >= 3
        ):
            raise ValueError(f"Unusable interval {tag} {j}")
        db = block("db")
        targets = {}
        for i in range(4):
            hz = frequency(db[:, np.arange(4) != i])
            targets[hz] = targets.get(hz, 0) | (1 << i)
        utc = str(timedelta(seconds=start + 2 * j)).zfill(8)
        projections = [(group, hz, bits) for hz, bits in targets.items()]
        if group == "transfer":
            # Same windows and quality mask. No magnetic peak selection for this control.
            projections.append(("fixed", 2.0, 15))
        for label, hz, bits in projections:
            w = HANN[mask]
            w /= w.sum()
            phase = np.exp(-2j * np.pi * hz * T[mask])
            kernel = 2 * w * (phase - w @ phase)
            components = [r]
            for key in ["e", "b", "db"]:
                z = np.tensordot(kernel, block(key)[mask], axes=1)
                components.extend([z.real, z.imag])
            for i, vector in enumerate(np.column_stack(components), start=1):
                yield [label, bits, utc, hz, int(mask.sum()), i, *(f"{v:.8f}" for v in vector)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--download", action="store_true")
    parser.add_argument("--holdout", action="store_true", help="rebuild the 05 UTC transfer set")
    args = parser.parse_args()
    groups = HOLDOUT if args.holdout else GROUPS
    manifest = "sha256-holdout.json" if args.holdout else "sha256-spatial.json"
    files = verify_files(args.cdf, args.download, manifest)
    with args.output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        names = ["r_km"] + [
            f"{key}_{part}" for key in ("E_mV_m", "B_nT", "dB_nT_s") for part in ("re", "im")
        ]
        writer.writerow(
            [
                "group",
                "targets",
                "utc",
                "hz",
                "valid",
                "probe",
                *(f"{name}_{a}" for name in names for a in "xyz"),
            ]
        )
        for group, bursts in groups.items():
            for burst in bursts:
                writer.writerows(reduce_burst(files, group, *burst))


if __name__ == "__main__":
    main()
