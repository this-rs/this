"""External transport assertions only. Selection, inference and review are Rust."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def pages(raw, document, driver):
    require(subprocess.check_output([driver], input=raw) == raw, "Atelier bytes")
    digest = hashlib.sha256(raw).hexdigest()
    rows, receipts, diagnoses, references = [], {}, {}, []
    while True:
        query = {"sha256": digest, "debut": len(rows), "limite": 4}
        page = json.loads(subprocess.check_output([driver, json.dumps(query)], input=raw))
        require(page["sha256"] == digest, "Atelier changed head")
        for field in ("initial", "units_left", "steps_left"):
            require(page[field] == document[field], f"Atelier {field}")
        rows.extend(page["rows"])
        receipts.update(page["receipts"])
        references.extend(page["references"])
        for d in page["diagnoses"]:
            diagnoses[d["id"]] = d
        if page["suivant"] is None:
            break
        require(page["suivant"] == len(rows) and page["rows"], "pagination did not advance")
    require(rows == document["rows"], "Atelier rows")
    require(receipts == {str(i): r for i, r in enumerate(document["receipts"])}, "Atelier receipts")
    require(sorted(references, key=str) == sorted(document["references"], key=str), "Atelier references")
    expected = {d["id"]: {k: v for k, v in d.items() if k != "journal"} for d in document["diagnoses"]}
    require(diagnoses == expected, "Atelier diagnoses")
    return digest


def projections(directory, tag, doc, composed=False):
    for domain in ("3d", "game"):
        projected = json.loads((directory / f"{tag}-{domain}.json").read_bytes())
        for table in ("rows", "diagnoses"):
            wanted = [r for r in doc[table] if r["object"].startswith(domain + "/")]
            require(projected[table] == wanted and (wanted or (tag == "rescue" and domain == "3d") or (composed and domain == "game")), domain + " " + table)
        wanted = {str(r["receipt"]): doc["receipts"][r["receipt"]]
                  for r in projected["rows"] if r["receipt"] is not None}
        require(projected["receipt_by_id"] == wanted, domain + " receipts")


def composed_views(directory, driver):
    for folder, names in [("primary", ("monitor", "withdrawn", "conflict-2", "conflict-4")),
                          ("corrected", ("monitor", "withdrawn")),
                          ("revised", ("revision", "retired"))]:
        for name in names:
            tag = f"{folder}/{name}"
            raw = (directory / f"{tag}.json").read_bytes()
            doc = json.loads(raw)
            digest = pages(raw, doc, driver)
            projections(directory, tag, doc, composed=True)
            print(tag, digest, len(doc["receipts"]), "receipts", len(doc["diagnoses"]), "diagnoses")


def compare(directory, driver):
    def load(name):
        return json.loads((directory / name).read_bytes())

    for tag in ("monitor", "fixed", "withdrawn", "rescue"):
        raw = (directory / "views" / (tag + ".json")).read_bytes()
        doc = json.loads(raw)
        digest = pages(raw, doc, driver)
        archived = [json.loads(line) for line in (directory / f"{tag}-archive.jsonl").read_text().splitlines()]
        require(len(archived) == len(doc["diagnoses"]) == (1 if tag == "rescue" else 4), "archive count")
        for d, a in zip(doc["diagnoses"], archived):
            require(d["id"] == a["id"], "archive order")
            if d["status"] in ("Invalidated", "Refused"):
                require(a["skip"] == d["status"], "retired evidence reused")
            else:
                ids = d["support"] + [f["receipt"] for f in d["forecasts"] if f["accepted"] is not None]
                require(sorted(ids) == sorted(a["history_links"]), "OBRain journal links")
        projections(directory, tag, doc)
        print(tag, digest, len(doc["receipts"]), "receipts", len(doc["references"]), "references",
              len(doc["diagnoses"]), "diagnoses")
    scene = load("views/rescue.json")
    reading = load("views/rescue-iris.json")
    require(reading["row"]["object"] == "game/sauvetage", "wrong game")
    require(reading["receipt"] == scene["receipts"][reading["row"]["receipt"]], "scene receipt")
    original, withdrawn = load("views/monitor.json"), load("views/withdrawn.json")
    require(original["receipts"] == withdrawn["receipts"], "history changed")
    for d in (1, 2):
        require(original["diagnoses"][d] == withdrawn["diagnoses"][d], "collateral withdrawal")
    answers = load("views/iris.json")
    require(len(answers) == len(original["receipts"]), "Iris coverage")
    for i, item in enumerate(answers):
        require(item["actor"] == "Iris" and item["id"] == i, "Iris identity")
        require(item["evidence"]["row"] == original["rows"][i], "Iris row")
        require(item["evidence"]["receipt"] == original["receipts"][i], "Iris receipt")
    old = load("views/withdrawn-iris.json")
    index = old["row"]["receipt"]
    require(old["row"] == withdrawn["rows"][index] and old["row"]["status"] == "Invalidated", "Iris expiry")
    require(old["receipt"] == original["receipts"][index], "Iris history")
    print("Iris", len(answers), "exact reads and one withdrawal")


if __name__ == "__main__":
    check = composed_views if sys.argv[3:] == ["--composed"] else compare
    check(Path(sys.argv[1]), sys.argv[2])
