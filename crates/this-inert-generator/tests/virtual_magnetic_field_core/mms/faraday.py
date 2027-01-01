"""Recompute the spectral Faraday test independently of Rust, including all 16 grids."""

import csv
import itertools
import sys
from pathlib import Path

import numpy as np
from spatial import GROUPS, HOLDOUT

STEPS = np.array([0.01, 0.2, 0.2])
OFFSETS = np.array(list(itertools.product([-1, 0, 1], repeat=3)))


def electric(r, e, hz):
    g = np.linalg.pinv(r - r.mean(axis=1, keepdims=True)).transpose(0, 2, 1)

    def curl(field):
        return -1000 * np.cross(g, field).sum(axis=1)

    m = e.mean(axis=1)
    power = np.mean(np.sum(abs(e) ** 2, axis=2), axis=1)
    q = np.sum(abs(m) ** 2, axis=1) / power
    phase = (e * m[:, None].conj()).sum(axis=2).imag / power[:, None]
    k = (g * phase[:, :, None]).sum(axis=1)
    scale = np.array([1.0, 1.0, 0.5])
    basis = [
        -1000j * np.cross([1.0, 0.0, 0.0], m * scale),
        -1000j * np.cross(k, m * scale),
        curl(e * scale) * q[:, None],
    ]
    return curl(e), np.stack(basis, axis=2) * np.sqrt(hz)[:, None, None], q


def load(label):
    training = label == "independent"
    name = "spatial.csv" if training else "holdout.csv"
    bursts = GROUPS[label] if training else HOLDOUT["transfer"]
    with Path(__file__).with_name(name).open() as stream:
        rows = [r for r in csv.reader(stream) if r[0] == label]
    weights = np.array([int(r[1]).bit_count() for r in rows[::4]])
    hz = np.array([float(r[3]) for r in rows[::4]])
    utc = [r[2].replace(":", "") for r in rows[::4]]
    episodes = np.searchsorted([b[0] for b in bursts], utc, side="right") - 1
    assert np.array_equal(np.bincount(episodes, weights), [4 * b[2] for b in bursts])
    data = np.array([r[6:] for r in rows], float).reshape(-1, 4, 7, 3)
    raw, basis, q = electric(data[:, :, 0], data[:, :, 1] + 1j * data[:, :, 2], hz)
    observed = (data[:, :, 5] + 1j * data[:, :, 6]).mean(axis=1)
    return episodes, raw, basis, observed, weights, q


def fit(raw, basis, observed, weights):
    w = np.sqrt(weights)
    x = (w[:, None, None] * basis).reshape(-1, 3)
    y = (w[:, None] * observed).ravel()
    f = (w[:, None] * raw).ravel()
    gain = np.vdot(f, y).real / np.vdot(f, f).real
    x, y = np.vstack([x.real, x.imag]), np.r_[y.real, y.imag]
    optimum = np.linalg.lstsq(x, y, rcond=None)[0]
    gram, rhs = x.T @ x, x.T @ y
    path = [np.zeros(3)]
    for level in range(16):
        grid = path[-1] + STEPS * OFFSETS * 2.0 ** (-level)
        loss = np.sum((grid @ gram) * grid, axis=1) - 2 * grid @ rhs
        loss[(grid < 0).any(axis=1)] = np.inf
        path.append(grid[13 if loss[13] == loss.min() else loss.argmin()])
    np.testing.assert_allclose(path[-1] / STEPS, optimum / STEPS, atol=2e-5, rtol=0)
    return gain, np.array(path)


def main():
    report = csv.writer(sys.stdout, lineterminator="\n")
    report.writerow(
        [
            "group",
            "subset",
            "weight",
            "raw",
            "reversed",
            "gain",
            "reversed_fit",
            *(f"level_{i}" for i in range(17)),
        ]
    )
    training = load("independent")
    frozen = fit(*training[1:5])
    for label in ["independent", "transfer", "fixed"]:
        episode, raw, basis, obs, w, q = training if label == "independent" else load(label)
        scaled = np.empty_like(raw)
        predicted = np.empty((*raw.shape, 17), complex)
        for i in range(7):
            test = episode == i
            if label == "independent":
                gain, path = fit(*(v[~test] for v in training[1:5]))
            else:
                gain, path = frozen
            scaled[test] = raw[test] * gain
            predicted[test] = basis[test] @ path.T
        variants = np.stack([raw, -raw, scaled, -predicted[:, :, -1]], axis=2)
        delta = np.concatenate([variants, predicted], axis=2) - obs[:, :, None]
        selections = {"all": episode >= 0}
        selections.update({f"burst_{i + 1}": episode == i for i in range(7)})
        q_bin = np.searchsorted([0.25, 0.5, 0.75], q, side="right")
        selections.update({f"Q_{i}": q_bin == i for i in range(4)})
        for key, keep in selections.items():
            weight = keep * w
            signal = weight @ (abs(obs) ** 2).sum(axis=1)
            scores = np.sqrt((weight @ (abs(delta) ** 2).sum(axis=1)) / signal)
            report.writerow([label, key, weight.sum(), *(f"{v:.10f}" for v in scores)])


if __name__ == "__main__":
    main()
