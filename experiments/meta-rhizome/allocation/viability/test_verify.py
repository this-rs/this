"""Mutation checks against actual receipts. Read-only, no native campaign here."""
import copy
import json
import sys
import unittest
from pathlib import Path
from finite_verify import replay
from producer_verify import guarded_choice

ROOT = Path(sys.argv.pop(1))


class RejectAlteration(unittest.TestCase):
    def test_paid_prefix(self):
        row = json.loads((ROOT / "protected.jsonl").read_bytes().splitlines()[0])
        key = (row["scenario"], row["rotation"], row["reverse"], tuple(row["classes"]))
        target = row["matched"]["7"]
        memo = {}
        replay(target, key, "matched", 7, memo)
        for field in ("short", "refused", "anticipating", "live"):
            with self.subTest(field=field):
                trial = copy.deepcopy(target)
                if field == "short":
                    trial["plan"].pop()
                if field == "refused":
                    trial["answers"][0] = None
                if field == "anticipating":
                    trial["plan"].reverse()
                if field == "live":
                    trial["live"][0] = []
                with self.assertRaises(ValueError):
                    replay(trial, key, "matched", 7, memo)

    def test_margin_and_hard_exclusion(self):
        log = json.loads((ROOT / "reserved/safe6-15-0-3d-game-brain.json").read_bytes())
        fourth = log["events"][3]["Acquire"]
        candidates = set(range(12)) - {3, 4, 5}

        def verify(event):
            guarded_choice(event, event["selection"], candidates, 3, None, "case 15")

        verify(fourth)
        for field in ("need", "admissible", "clause"):
            with self.subTest(field=field):
                changed = copy.deepcopy(fourth)
                choices = changed["alternatives"]
                k = next(i for i, p in enumerate(choices["pool"]) if p["probe"] == 7)
                if field == "clause":
                    choices["forbidden"].remove([[2, k]])
                else:
                    choices["pool"][k]["allocation"]["reserve"][field] = True
                with self.assertRaises(ValueError):
                    verify(changed)


if __name__ == "__main__":
    unittest.main()
