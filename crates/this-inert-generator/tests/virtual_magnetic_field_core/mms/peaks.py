"""Reproduce the strict harmonics from the five B-selected bursts on 4 November 2015."""

import argparse
import csv
from pathlib import Path

import cdflib
import numpy as np
from prepare import fields, verify_files

# Burst ID, start UTC, frequency in Hz. Ranked using magnetometry only.
PEAKS = [
    ("050214", "05:03:12", 1.0),
    ("043404", "04:35:06", 1.0),
    ("043824", "04:38:56", 1.5),
    ("061134", "06:11:58", 2.0),
    ("080514", "08:06:22", 1.0),
]


def measure_peak(files, burst, utc, hz):
    start = cdflib.cdfepoch.compute_tt2000([2015, 11, 4, *map(int, utc.split(":")), 0, 0, 0])
    edges = np.arange(257) / 128
    sources = [f for f in files if "_mec_" in f.name or "20151104" + burst in f.name]
    probes = [fields(sources, f"mms{i}", edges, start, "mec") for i in range(1, 5)]
    mask = np.logical_and.reduce([d["fields_ok"] for d in probes])
    t = (edges[:-1] + edges[1:]) / 2
    w = np.hanning(256)[mask]
    if not w.sum():
        raise ValueError(f"No usable harmonic at {utc}")
    w /= w.sum()
    phase = np.exp(-2j * np.pi * hz * t[mask])
    # Identical linear projection of E, B, and the measured change per second.
    # Remove the weighted DC component under the actual shared mask.
    kernel = 2 * w * (phase - w @ phase)
    for i, d in enumerate(probes, start=1):
        r = d["pos"][mask].mean(axis=0)
        amplitudes = []
        for key in ("e", "b", "db"):
            z = kernel @ d[key][mask]
            amplitudes.extend([*z.real, *z.imag])
        yield [utc, hz, int(mask.sum()), i, *(f"{x:.8f}" for x in [*r, *amplitudes])]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    files = verify_files(args.cdf, args.download, "sha256-peaks.json")
    with args.output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        names = ["r_km"] + [
            f"{key}_{part}" for key in ("E_mV_m", "B_nT", "dB_nT_s") for part in ("re", "im")
        ]
        writer.writerow(
            ["utc", "hz", "valid", "probe", *(f"{name}_{a}" for name in names for a in "xyz")]
        )
        for peak in PEAKS:
            writer.writerows(measure_peak(files, *peak))


if __name__ == "__main__":
    main()
