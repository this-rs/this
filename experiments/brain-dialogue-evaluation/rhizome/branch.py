"""Synthetic, offline observations. The deployed dialogue ABI is never called here."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import numpy as np

MODEL = "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db"
SEEDS = "f554e12eac0c6036d7e795c8138e9b74cf17b4c7bd13355a2a8de403b6a0efec"
LAYERS = (1, 6, 12, 20)
SIZE = 256
DIM = 896


def rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def emit(file, value):
    print(json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")), file=file)


def native(program, requests):
    payload = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in requests)
    out = subprocess.run([program.resolve()], input=payload, text=True, stdout=subprocess.PIPE, check=True)
    values = list(map(json.loads, out.stdout.splitlines()))
    if len(requests) != len(values):
        raise ValueError("incomplete planner stream")
    return values


def extract(program, strings):
    features = native(program, [dict(op="features", text=t) for t in strings])
    return np.array([i for f in features for i in f], dtype=np.uint16), np.array(
        [0] + list(np.cumsum(list(map(len, features)))), dtype=np.int32)


def incidence(ids, offsets):
    x = np.zeros((len(offsets) - 1, 16384), dtype=np.float64)
    for row, left, right in zip(x, offsets[:-1], offsets[1:], strict=True):
        row[ids[left:right]] = 1.
    return x


def unit(x):
    return x / np.maximum(np.linalg.norm(x, axis=-1, keepdims=True), 1e-10)


def digest(path):
    from hashlib import file_digest
    with path.open("rb") as f:
        return file_digest(f, "sha256").hexdigest()


def receipt(path, sources, observer=None, record=False):
    # For accidental mix-ups. Keep the final manifest in a separate trusted
    # location, since digests beside mutable files are not authentication.
    filename = path.with_name(path.name + ".json")
    fields = dict(sha256=digest(path), model=MODEL, layers=list(LAYERS),
                  source=digest(sources), seeds=SEEDS, version=1)
    if record:
        fields["observer"] = digest(observer)
        with filename.open("x") as f:
            emit(f, fields)
    else:
        stored = json.loads(filename.read_text())
        if not stored.get("observer") or any(stored.get(k) != v for k, v in fields.items()):
            raise ValueError("unmatched observation provenance")
        return stored


def donor(path, count):
    h = np.fromfile(path, dtype="<f4").astype("float64").reshape(count, len(LAYERS), DIM)
    if not np.all(np.isfinite(h)) or np.any(np.linalg.norm(h, axis=-1) < 1e-10):
        raise ValueError("invalid donor observations")
    return h


def fit(args):
    seeds = Path(__file__).with_name("contexts.txt")
    lines = seeds.read_text().splitlines()
    if sha256(seeds.read_bytes()).hexdigest() != SEEDS or len(set(lines)) != SIZE or len(lines) != SIZE:
        raise ValueError("calibration corpus changed")
    ids, offsets = extract(args.plan, lines)
    x = incidence(ids, offsets)
    weights = np.log((SIZE + 1) / (1 + x.sum(axis=0))) + 1
    x = unit(x * weights)
    # Dual ridge fit to the four frozen geometries, no supervised reference labels.
    inv = np.linalg.solve(x @ x.T + 0.25 * np.eye(SIZE), np.eye(SIZE))
    training = receipt(args.train, seeds)
    h = donor(args.train, SIZE)
    center = h.mean(axis=0)
    z = unit(h - center).reshape(SIZE, -1)
    gram = z @ z.T / len(LAYERS)
    # Same coefficients, but with wrong labels or no donor geometry.
    permuted = np.roll(gram, (103, 103), axis=(0, 1))
    for name, geometry in [("graft", gram), ("shuffled", permuted), ("identity", np.eye(SIZE))]:
        metric = (inv @ geometry @ inv.T).astype("<f4")
        with (args.out / (name + ".npz")).open("xb") as f:
            np.savez_compressed(f, ids=ids, offsets=offsets, metric=metric, model=MODEL,
                                seeds=SEEDS, mode=name, version=1)
    with (args.out / "center.npy").open("xb") as f:
        np.save(f, center, allow_pickle=False)
    for name in ("graft.npz", "shuffled.npz", "identity.npz", "center.npy"):
        with (args.out / (name + ".json")).open("x") as f:
            emit(f, dict(training=training, name=name, sha256=digest(args.out / name)))


def check_asset(path):
    metadata = json.loads(path.with_name(path.name + ".json").read_text())
    if (metadata["name"] != path.name or metadata["sha256"] != digest(path)
            or metadata["training"]["model"] != MODEL or metadata["training"]["source"] != SEEDS):
        raise ValueError("asset mismatch")
    return metadata["training"]


def as_votes(sim):
    # Affine transformation keeps the ordering on each scale, even below zero.
    return np.rint(5000 * (np.clip(sim, -1., 1.) + 1)).astype(int).tolist()


def verify_plan(request, result):
    # Small independent check of the weighted optimum, also when a slot is reserved.
    from itertools import combinations
    lenses = request["lenses"]
    ids = list(range(1, len(lenses[0]) + 1))
    def score(subset):
        value = sum(1 << (i-1) for i in subset)
        for lens in lenses:
            supports = [lens[i-1] for i in subset]
            value += 32 * (sum(supports) + max(supports))
        return value
    expected = max((score(s), list(s)) for s in combinations(ids, request["slots"])
                   if not request["keep"] or request["keep"] in s)
    if (result["utility"], result["inspect"]) != expected or result["open"] != [0] + ids:
        raise ValueError("incorrect inspection plan")


def inputs(path):
    dialogs = rows(path)
    if not dialogs or len(set(d["id"] for d in dialogs)) != len(dialogs):
        raise ValueError("empty or duplicate conversation")
    for d in dialogs:
        if len(d["turns"]) != 5 or any(not t or "\n" in t or "\r" in t for t in d["turns"]):
            raise ValueError("expected five single-line statements")
    return dialogs


def observe(args):
    with args.model.open("rb") as f:
        from hashlib import file_digest
        if file_digest(f, "sha256").hexdigest() != MODEL:
            raise ValueError("unexpected GGUF")
    if args.questions:
        lines = [text for d in inputs(args.questions) for text in d["turns"]]
    else:
        lines = Path(__file__).with_name("contexts.txt").read_text().splitlines()
    with args.out.open("xb") as out:
        subprocess.run([args.observer.resolve(), args.model], input=("\n".join(lines)+"\n").encode(),
                       stdout=out, check=True)
    donor(args.out, len(lines))
    receipt(args.out, args.questions or Path(__file__).with_name("contexts.txt"),
            args.observer, record=True)


def signals(args, strings):
    ids, offsets = extract(args.plan, strings)
    x = incidence(ids, offsets)
    training = check_asset(args.metric)
    with np.load(args.metric, allow_pickle=False) as data:
        if data["version"] != 1 or data["model"] != MODEL or data["seeds"] != SEEDS:
            raise ValueError("metric provenance mismatch")
        seeds = incidence(data["ids"], data["offsets"])
        metric = data["metric"].astype("float64")
        mode = str(data["mode"])
    if mode not in {"graft", "shuffled", "identity"} or seeds.shape[0] != SIZE:
        raise ValueError("unexpected calibration")
    if metric.shape != (SIZE, SIZE) or not np.isfinite(metric).all():
        raise ValueError("invalid metric")
    weights = np.log((SIZE + 1) / (1 + seeds.sum(axis=0))) + 1
    x = unit(x * weights)
    dots = x @ unit(seeds * weights).T
    # Compress each utterance using only native features and the frozen metric.
    transformed = dots @ metric
    norm = np.sqrt(np.maximum(np.sum(transformed * dots, axis=1), 1e-14))

    raw = None
    if args.observations or args.center:
        if not (args.observations and args.center):
            raise ValueError("raw ablation requires both inputs")
        inference = receipt(args.observations, args.questions)
        if check_asset(args.center) != training or inference["observer"] != training["observer"]:
            raise ValueError("inconsistent observation source")
        center = np.load(args.center, allow_pickle=False)
        if center.shape != (len(LAYERS), DIM) or not np.isfinite(center).all():
            raise ValueError("bad donor mean")
        raw = unit(donor(args.observations, len(x)) - center)

    for i in range(len(strings)):
        start = i - i % 5
        if i - start < 2:
            continue
        past = slice(start, i)
        local = x[past] @ x[i]
        projected = (dots[past] @ transformed[i]) / (norm[past] * norm[i])
        lenses = {"lexical": [as_votes(local)], mode: [as_votes(projected)]}
        if raw is not None:
            direct = [as_votes(raw[past, k] @ raw[i, k]) for k in range(len(LAYERS))]
            for k, layer in enumerate(LAYERS):
                lenses[f"layer{layer}"] = [direct[k]]
            lenses["direct"] = direct
            lenses["mean"] = [np.rint(np.mean(direct, axis=0)).astype(int).tolist()]
        yield i, lenses


def predict(args):
    dialogs = inputs(args.questions)
    strings = [t for d in dialogs for t in d["turns"]]
    tasks, records = [], []
    for i, lenses in signals(args, strings):
        t = i % 5 + 1
        d = dialogs[i//5]
        prefix = json.dumps(d["turns"][:t], ensure_ascii=False, separators=(",", ":")).encode()
        record = dict(id=d["id"], t=t, prefix=sha256(prefix).hexdigest(),
                      lenses=lenses, plans={})
        records.append(record)
        lexical = lenses["lexical"][0]
        keep = max(range(1, t), key=lambda k: (lexical[k-1], k))
        for mode, scores in lenses.items():
            for slots, reserve in ((1, None), (2, None), (2, keep)):
                if reserve and (mode == "lexical" or mode.startswith("layer")):
                    continue
                key = mode + ("_protected" if reserve else "") + "_" + str(slots)
                request = dict(op="inspect", lenses=scores, slots=slots, keep=reserve)
                tasks.append((record, key, request))
    results = native(args.plan, [x[2] for x in tasks])
    for (record, key, req), res in zip(tasks, results, strict=True):
        verify_plan(req, res)
        record["plans"][key] = res
    with args.out.open("x") as f:
        for record in records:
            emit(f, record)


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(required=True)
    for name, run, required, optional in [
        ("observe", observe, ("observer", "model"), ("questions",)),
        ("fit", fit, ("plan", "train"), ()),
        ("predict", predict, ("plan", "metric", "questions"), ("observations", "center")),
    ]:
        task = sub.add_parser(name)
        task.set_defaults(run=run)
        for arg in ("out",) + required + optional:
            task.add_argument("--" + arg, required=arg not in optional, type=Path)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
