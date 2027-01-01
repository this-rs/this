"""Reproduce MMS four-probe field comparisons. No network by default."""

import argparse
import csv
import hashlib
import itertools
import json
import subprocess
from datetime import datetime, timedelta
from pathlib import Path

import cdflib
import numpy as np

# Start UTC, duration in seconds, immutable manifest, position source.
EVENTS = {
    "20151016": (datetime(2015, 10, 16, 13, 5, 30), 120, "sha256.json", "mec"),
    "20151104": (datetime(2015, 11, 4, 4, 57, 40), 108, "sha256-20151104.json", "mec"),
    "20170711": (datetime(2017, 7, 11, 22, 33, 30), 120, "sha256-20170711.json", "fgm"),
}

API = "https://lasp.colorado.edu/mms/sdc/public/files/api/v1/download/science?file="
CHARGE = 1.602176634e-19
EPSILON = 8.8541878128e-12
MU = 1.25663706212e-6


def verify_files(root, download, manifest):
    hashes = json.loads(Path(__file__).with_name(manifest).read_text())
    root.mkdir(exist_ok=True, parents=True)
    for name, digest in hashes.items():
        path = root / name
        if not path.exists() and download:
            subprocess.run(
                [
                    "curl",
                    "--fail",
                    "--location",
                    "--retry",
                    "2",
                    "--max-time",
                    "180",
                    "--output",
                    str(path),
                    API + name,
                ],
                check=True,
            )
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Unexpected data in {path}")
    return [root / name for name in hashes]


def times(cdf, origin, name="Epoch"):
    if cdf.varinq(name).Data_Type_Description != "CDF_TIME_TT2000":
        raise ValueError(f"{name} must be TT2000")
    t = (cdf.varget(name) - origin) * 1e-9
    if not np.all(np.diff(t) > 0):
        raise ValueError("Non-monotone TT2000 epochs")
    return t


def measure(cdf, key, unit):
    attrs = cdf.varattsget(key)
    x = cdf.varget(key).astype(float)
    if attrs["UNITS"] != unit:
        raise ValueError(f"Wrong units for {key}")
    ok = np.isfinite(x) & (x >= attrs["VALIDMIN"]) & (x <= attrs["VALIDMAX"])
    return x, ok.reshape(len(x), -1).all(axis=1)


def average(t, x, good, edges, max_gap):
    """Trapezoid integral of linear interpolant, and endpoint difference per second.
    Reject the entire interval if any contributing knot is suspect. No gap filling.
    The magnitude of the reported density error is only a diagnostic.
    """
    if t[0] > edges[0] or t[-1] < edges[-1]:
        raise ValueError("Incomplete time interval")
    out = []
    for a, b in itertools.pairwise(edges):
        left = t.searchsorted(a, side="right") - 1
        right = t.searchsorted(b, side="left")
        time, v = t[left : right + 1], x[left : right + 1]
        ok = good[left : right + 1].all() and np.max(np.diff(time)) < max_gap
        lo = v[0] + (v[1] - v[0]) * ((a - time[0]) / (time[1] - time[0]))
        hi = v[-1] + (v[-2] - v[-1]) * ((time[-1] - b) / (time[-1] - time[-2]))
        knots = np.r_[a, time[1:-1], b]
        y = np.vstack((lo, v[1:-1], hi))
        integral = np.trapezoid(y, knots, axis=0)
        out.append(np.r_[float(ok), integral / (b - a), (hi - lo) / (b - a)])
    return np.array(out)


def fields(files, sc, edges, origin, position_source):
    def instrument(key):
        (path,) = [f for f in files if f.name.startswith(sc + "_") and key in f.name]
        return cdflib.CDF(path)

    c = instrument("_edp_")

    def edp(key):
        return f"{sc}_edp_{key}_brst_l2"

    e, ok = measure(c, edp("dce_gse"), "mV/m")
    ok &= (c.varget(edp("quality")) == 3) & (c.varget(edp("bitmask")) == 0)
    electric = average(times(c, origin, edp("epoch")), e, ok, edges, 1.1 / 8192)

    c = instrument("_fgm_")
    b, ok = measure(c, sc + "_fgm_b_gse_brst_l2", "nT")
    ok &= (c.varget(sc + "_fgm_flag_brst_l2") == 0) & (c.varget(sc + "_fgm_hirange_brst_l2") == 0)
    magnetic = average(times(c, origin), b[:, :3], ok, edges, 1.1 / 128)

    mec = instrument("_mec_")
    # In the magnetotail MEC positions exceed this product's VALIDMIN.
    # Use the co-distributed FGM definitive state vectors on their own epochs.
    if position_source == "fgm":
        pos, good_pos = measure(c, sc + "_fgm_r_gse_brst_l2", "km")
        clock = times(c, origin, "Epoch_state")
    else:
        pos, good_pos = measure(mec, sc + "_mec_r_gse", "km")
        clock = times(mec, origin)
    vel, good_vel = measure(mec, sc + "_mec_v_gse", "km/s")
    position = average(clock, pos[:, :3], good_pos, edges, 31)
    velocity = average(times(mec, origin), vel, good_vel, edges, 31)
    if not (position[:, 0].all() and velocity[:, 0].all()):
        raise ValueError(f"Unusable orbit for {sc}")

    return {
        "pos": position[:, 1:4],
        "vel": velocity[:, 1:4],
        "magnetic_ok": magnetic[:, 0].astype(bool),
        "e": electric[:, 1:4],
        "b": magnetic[:, 1:4],
        "de": electric[:, 4:7],
        "db": magnetic[:, 4:7],
        "fields_ok": (electric[:, 0] * magnetic[:, 0]).astype(bool),
    }


def spacecraft(files, sc, edges, origin, position_source):
    result = fields(files, sc, edges, origin, position_source)

    def particles(species):
        (path,) = [f for f in files if f.name.startswith(sc + "_") and species + "-moms" in f.name]
        c = cdflib.CDF(path)

        def key(k):
            return f"{sc}_{species}_{k}_brst"

        # FPI timestamps mark starts of integrations; use their centers.
        plus = np.asarray(c.varget("Epoch_plus_var")).item()
        minus = np.asarray(c.varget("Epoch_minus_var")).item()
        if minus != 0 or not np.isclose(plus, {"des": 0.03, "dis": 0.15}[species]):
            raise ValueError("Unexpected FPI integration time")
        t = times(c, origin) + plus / 2
        n, good_n = measure(c, key("numberdensity"), "cm^-3")
        u, good_u = measure(c, key("bulkv_gse"), "km/s")
        dn, good_dn = measure(c, key("numberdensity_err"), "cm^-3")
        spin, good_spin = measure(c, key("bulkv_spintone_gse"), "km/s")
        ok = good_n & good_u & good_dn & good_spin & (c.varget(key("errorflags")) == 0)
        flux = n[:, None] * u
        return average(t, np.column_stack((flux, n, dn, n[:, None] * spin)), ok, edges, 1.1 * plus)

    ions, electrons = particles("dis"), particles("des")
    fpi_ok = (ions[:, 0] * electrons[:, 0]).astype(bool)
    # J in nA/m^2 under the singly charged ion approximation.
    j = CHARGE * 1e18 * (ions[:, 1:4] - electrons[:, 1:4])
    # Sensitivity only. Removing spin tones can also remove real variability.
    j_des = j + CHARGE * 1e18 * electrons[:, 6:9]
    j_both = j_des - CHARGE * 1e18 * ions[:, 6:9]
    return {
        "j_des": j_des,
        "j_both": j_both,
        **result,
        "j": j,
        "n_i": ions[:, 4],
        "n_e": electrons[:, 4],
        "dn_i": ions[:, 5],
        "dn_e": electrons[:, 5],
        "fpi_ok": fpi_ok,
    }


def curl(g):
    # g[time, derivative axis, field component]
    return np.stack(
        (g[:, 1, 2] - g[:, 2, 1], g[:, 2, 0] - g[:, 0, 2], g[:, 0, 1] - g[:, 1, 0]), axis=1
    )


def compare(probes):
    data = {k: np.stack([s[k] for s in probes], axis=1) for k in probes[0]}
    good = data["fields_ok"].all(axis=1)
    full = good & data["fpi_ok"].all(axis=1)
    pos = data["pos"]
    centered = pos - pos.mean(axis=1, keepdims=True)
    weights = np.linalg.pinv(centered)
    gb, ge = weights @ data["b"], weights @ data["e"]
    div_b, div_e = np.trace(gb, axis1=1, axis2=2), np.trace(ge, axis1=1, axis2=2)
    # Common translating frame; sensitivity if E were already Earth-frame.
    velocity = data["vel"].mean(axis=1)
    motion = np.einsum("ni,nij->nj", velocity, gb)
    motion_e = np.einsum("ni,nij->nj", velocity, ge)
    db = data["db"].mean(axis=1)
    faraday = -1e3 * curl(ge)
    j_disp = EPSILON * 1e6 * data["de"].mean(axis=1)
    j_curl = curl(gb) * (1e-3 / MU)
    j_fpi = data["j"].mean(axis=1)
    n_field = div_e * 1e-12 * EPSILON / CHARGE
    n_fpi = (data["n_i"] - data["n_e"]).mean(axis=1)
    n_stat = np.hypot(data["dn_i"], data["dn_e"]).mean(axis=1)
    metrics = {
        "fields_ok": good,
        "full": full,
        "condition": np.linalg.cond(centered),
        "div_b": div_b,
        "curl_b_norm": np.linalg.norm(curl(gb), axis=1),
        "grad_b_norm": np.linalg.norm(gb, axis=(1, 2)),
        "db": db,
        "motion": motion,
        "faraday": faraday,
        "j_curl": j_curl,
        "j_disp": j_disp,
        "j_fpi": j_fpi,
        "motion_j": EPSILON * 1e6 * motion_e,
        "j_des": data["j_des"].mean(axis=1),
        "j_both": data["j_both"].mean(axis=1),
        "n_field": n_field,
        "n_fpi": n_fpi,
        "n_stat": n_stat,
        "leverage": np.linalg.norm(weights, axis=1).sum(axis=1),
    }
    if not np.all(np.isfinite(metrics["condition"])) or np.max(metrics["condition"]) > 3:
        raise ValueError("Degenerate tetrahedron")
    return data, metrics


def rms(x):
    if len(x) == 0:
        return None
    return float(np.sqrt(np.sum(x * x) / len(x)))


def pair(lhs, rhs):
    if not len(lhs):
        return None
    scale = rms(lhs)
    product = np.linalg.norm(lhs) * np.linalg.norm(rhs)
    return {
        "lhs": scale,
        "rhs": rms(rhs),
        "residual": rms(lhs - rhs),
        "opposite_sign": rms(lhs + rhs),
        "normalized": rms(lhs - rhs) / scale if scale else None,
        "cosine": float(np.sum(lhs * rhs) / product) if product else None,
    }


def faces(data):
    """Stokes on each oriented triangle. No fourth electric or particle sample required."""

    def dot(a, b):
        return (a * b).sum(axis=1)

    def evaluate(face):
        r = data["pos"][:, face]
        normal = np.cross(r[:, 1] - r[:, 0], r[:, 2] - r[:, 0])
        area = np.linalg.norm(normal, axis=1) / 2
        if not (area > 0).all():
            raise ValueError("Degenerate face")
        unit = normal / (2 * area[:, None])

        def projection(key):
            return dot(unit, data[key][:, face].mean(axis=1))

        def circulation(key):
            field = data[key][:, face]
            return (
                sum(
                    dot(r[:, j] - r[:, i], (field[:, i] + field[:, j]) / 2)
                    for i, j in [(0, 1), (1, 2), (2, 0)]
                )
                / area
            )

        g = data["fields_ok"][:, face].all(axis=1)
        f = g & data["fpi_ok"][:, face].all(axis=1)
        return {
            "fields": int(g.sum()),
            "full": int(f.sum()),
            "faraday": pair(projection("db")[g], -1e3 * circulation("e")[g]),
            "ampere": pair(
                (1e-3 / MU) * circulation("b")[f],
                (projection("j") + EPSILON * 1e6 * projection("de"))[f],
            ),
        }

    return {
        "".join(str(i + 1) for i in face): evaluate(face)
        for face in itertools.combinations(range(4), 3)
    }


def diagnostics(data, m):
    g, f = m["fields_ok"], m["full"]
    mag = data["magnetic_ok"].all(axis=1)
    currents = mag & data["fpi_ok"].all(axis=1)

    return {
        "total": len(g),
        "magnetic_only": {
            "count": int(mag.sum()),
            "div_b": rms(m["div_b"][mag]),
            "grad_b": rms(m["grad_b_norm"][mag]),
            "with_particles": int(currents.sum()),
            # Without E the displacement current is not known.
            "current_without_displacement": pair(m["j_curl"][currents], m["j_fpi"][currents]),
        },
        "faces": faces(data),
        "fields": int(g.sum()),
        "full": int(f.sum()),
        "div_b": rms(m["div_b"][g]),
        "grad_b": rms(m["grad_b_norm"][g]),
        "curl_b": rms(m["curl_b_norm"][g]),
        "faraday": pair(m["db"][g], m["faraday"][g]),
        "fixed_frame": pair((m["db"] - m["motion"])[g], m["faraday"][g]),
        "ampere": pair(m["j_curl"][f], (m["j_fpi"] + m["j_disp"])[f]),
        "ampere_des": pair(m["j_curl"][f], (m["j_des"] + m["j_disp"])[f]),
        "ampere_both": pair(m["j_curl"][f], (m["j_both"] + m["j_disp"])[f]),
        "displacement": rms(m["j_disp"][f]),
        "motion_current": rms(m["motion_j"][f]),
        "density_field": rms(m["n_field"][f]),
        "density_fpi": rms(m["n_fpi"][f]),
        "density_err_scale": rms(m["n_stat"][f]),
        "max_cond": float(m["condition"].max()),
        "leverage": float(m["leverage"].max()),
    }


def export(out, data, metrics, edges, start):
    # Keep every interval and quality decision. Do not export rejected observations as zeros.
    vectors = {
        "pos": "r_{}_km",
        "vel": "v_{}_km_s",
        "e": "E_{}_mV_m",
        "b": "B_{}_nT",
        "de": "dE_{}_mV_m_s",
        "db": "dB_{}_nT_s",
        "j": "J_{}_nA_m2",
    }
    densities = ["n_i", "n_e", "dn_i", "dn_e"]
    names = [pattern.format(axis) for pattern in vectors.values() for axis in "xyz"]

    def utc(t):
        return (start + timedelta(seconds=float(t))).isoformat(timespec="milliseconds") + "Z"

    with (out / "mms.csv").open("w", newline="") as fp:
        rows = csv.writer(fp, lineterminator="\n")
        rows.writerow(
            [
                "window",
                "utc_start",
                "probe",
                "fields_ok",
                "fpi_ok",
                *names,
                *(name + "_cm3" for name in densities),
            ]
        )
        for k, t in enumerate(edges[:-1]):
            for s in range(4):
                g = data["fields_ok"][k, s]
                f = data["fpi_ok"][k, s]
                vals = [v for key in vectors for v in data[key][k, s]]
                vals.extend(data[key][k, s] for key in densities)
                valid = [True] * 6 + [g] * 12 + [f] * 7
                rows.writerow(
                    [
                        k,
                        utc(t),
                        s + 1,
                        int(g),
                        int(f),
                        *(f"{v:.7f}" if ok else "" for v, ok in zip(vals, valid, strict=True)),
                    ]
                )

    with (out / "diagnostics.csv").open("w", newline="") as fp:
        rows = csv.writer(fp, lineterminator="\n")
        rows.writerow(
            [
                "window",
                "utc_start",
                "fields_ok",
                "full",
                "div_B_nT_km",
                "grad_B_norm_nT_km",
                "observed_dB_nT_s",
                "faraday_error_nT_s",
                "curlB_over_mu0_nA_m2",
                "ampere_error_nA_m2",
                "charge_E_cm3",
                "charge_FPI_cm3",
                "ampere_DES_despin_error_nA_m2",
                "ampere_both_despin_error_nA_m2",
            ]
        )
        for k, t in enumerate(edges[:-1]):
            g, f = metrics["fields_ok"][k], metrics["full"][k]
            m = {key: v[k] for key, v in metrics.items()}
            rows.writerow(
                [
                    k,
                    utc(t),
                    int(g),
                    int(f),
                    *(
                        [
                            m["div_b"],
                            m["grad_b_norm"],
                            np.linalg.norm(m["db"]),
                            np.linalg.norm(m["db"] - m["faraday"]),
                        ]
                        if g
                        else [""] * 4
                    ),
                    *(
                        [
                            np.linalg.norm(m["j_curl"]),
                            np.linalg.norm(m["j_curl"] - m["j_fpi"] - m["j_disp"]),
                            m["n_field"],
                            m["n_fpi"],
                            np.linalg.norm(m["j_curl"] - m["j_des"] - m["j_disp"]),
                            np.linalg.norm(m["j_curl"] - m["j_both"] - m["j_disp"]),
                        ]
                        if f
                        else [""] * 6
                    ),
                ]
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cdf", type=Path, help="directory with the original 20 CDFs")
    parser.add_argument("out", type=Path, help="directory for the reduced tables")
    parser.add_argument(
        "--download", action="store_true", help="fetch missing NASA files with curl"
    )
    parser.add_argument("--event", choices=EVENTS, default="20151016")
    args = parser.parse_args()
    start, seconds, manifest, position_source = EVENTS[args.event]
    origin = cdflib.cdfepoch.compute_tt2000([*start.timetuple()[:6], 0, 0, 0])
    files = verify_files(args.cdf, args.download, manifest)
    args.out.mkdir(exist_ok=True, parents=True)
    summary = {}
    for ms in (150, 300, 600):
        edges = np.arange(0, seconds * 1000 + 1, ms) / 1000.0
        probes = [spacecraft(files, f"mms{i}", edges, origin, position_source) for i in range(1, 5)]
        data, m = compare(probes)
        summary[ms] = diagnostics(data, m)
        if ms == 300:
            export(args.out, data, m, edges, start)
    report = json.dumps(summary, indent=2, allow_nan=False)
    (args.out / "metrics.json").write_text(report + "\n")
    print(report)


if __name__ == "__main__":
    main()
