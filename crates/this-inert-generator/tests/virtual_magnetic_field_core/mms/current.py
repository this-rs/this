"""Rebuild current.csv and print full-precision references from the October MMS CDFs.

Run python3 current.py /path/to/cdf current.csv [--download] next to prepare.py.
The time blocks are diagnostics. No gain, delay or other parameter is fitted.
"""

import argparse
import csv
from pathlib import Path

import cdflib
import numpy as np
from prepare import (
    CHARGE,
    EVENTS,
    average,
    compare,
    measure,
    pair,
    spacecraft,
    times,
    verify_files,
)


def flux(files, sc, species, edges, origin):
    """Average the product n*v on its native time axis, as in prepare.spacecraft."""
    (path,) = [p for p in files if p.name.startswith(sc + "_") and species + "-moms" in p.name]
    cdf = cdflib.CDF(path)
    # spacecraft() has already validated start timestamps, durations and all quality flags.
    dt = np.asarray(cdf.varget("Epoch_plus_var")).item()
    t = times(cdf, origin) + dt / 2
    n, valid_n = measure(cdf, f"{sc}_{species}_numberdensity_brst", "cm^-3")
    v, valid_v = measure(cdf, f"{sc}_{species}_bulkv_gse_brst", "km/s")
    return average(t, n[:, None] * v, valid_n & valid_v, edges, 1.1 * dt)[:, 1:4]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    start, seconds, manifest, pos = EVENTS["20151016"]
    origin = cdflib.cdfepoch.compute_tt2000([*start.timetuple()[:6], 0, 0, 0])
    files = verify_files(args.cdf, args.download, manifest)
    edges = np.arange(0, seconds * 1000 + 1, 300) / 1000
    probes = []
    for i in range(1, 5):
        sc = f"mms{i}"
        probe = spacecraft(files, sc, edges, origin, pos)
        probe["fi"] = flux(files, sc, "dis", edges, origin)
        probe["fe"] = flux(files, sc, "des", edges, origin)
        probes.append(probe)
    data, metrics = compare(probes)
    windows = np.flatnonzero(metrics["full"])
    if len(windows) != 254:
        raise ValueError("Unexpected MMS quality mask")
    ni, ne = (data[key][windows, :, None] for key in ("n_i", "n_e"))
    if not (np.all(ni > 0) and np.all(ne > 0)):
        raise ValueError("Invalid FPI density")
    fi, fe = (data[key][windows] for key in ("fi", "fe"))
    np.testing.assert_allclose(
        CHARGE * 1e18 * (fi - fe), data["j"][windows], rtol=1e-12, equal_nan=False
    )

    # Reference via the SVD gradient in prepare.compare, before CSV rounding.
    # Average the current over probes only after forming the closure at each site.
    diff = fi / ni - fe / ne
    variants = [fi - fe, ne * diff, ni * diff, (ni + ne) / 2 * diff]
    curl = metrics["j_curl"][windows]
    rhs = [CHARGE * 1e18 * v.mean(axis=1) + metrics["j_disp"][windows] for v in variants]
    for v in rhs:
        print(pair(curl, v))
    for block in range(5):
        keep = windows // 80 == block
        print(
            block,
            int(keep.sum()),
            [pair(curl[keep], v[keep])["normalized"] for v in rhs],
        )

    with args.output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        names = ["r_km", "E_mV_m", "B_nT", "dE_mV_m_s", "fi_cm-3_km_s", "fe_cm-3_km_s"]
        writer.writerow(
            [
                "window",
                "probe",
                *(f"{name}_{a}" for name in names for a in "xyz"),
                "ni_cm-3",
                "ne_cm-3",
            ]
        )
        for k in windows:
            for i in range(4):
                row = [x for key in ("pos", "e", "b", "de", "fi", "fe") for x in data[key][k, i]]
                row.extend([data["n_i"][k, i], data["n_e"][k, i]])
                writer.writerow([k, i + 1, *(f"{x:.7f}" for x in row)])


if __name__ == "__main__":
    main()
