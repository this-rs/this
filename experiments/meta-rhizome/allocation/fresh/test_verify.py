"""Small positive and adversarial controls for the fresh panel audit."""
import unittest
from copy import deepcopy
from itertools import product

import verify as v
from dual import protected


class Audit(unittest.TestCase):
    def test_scoped_refusal_requires_both_evidence_and_policy(self):
        ordinary = dict(source="receipt")
        structural = dict(ordinary, factor_wide=True)
        for scoped, proof in product((False, True), repeat=2):
            def check(event):
                return v.refusal(event, "receipt", scoped, proof, "purchase")

            expected, invalid = ((structural, ordinary) if scoped and proof
                                 else (ordinary, structural))
            self.assertEqual(check(expected), scoped and proof)
            for bad in (invalid, dict(expected, source="other"), dict(expected, factor_wide=False)):
                with self.assertRaises(ValueError):
                    check(bad)

    def test_digest_binds_stimulus_and_observation(self):
        frame = v.decode((v.HERE / "packets/brain.jsonl").read_bytes().splitlines()[0])["frame"]
        contract = v.instrument("brain", False)
        receipt = v.receipt(frame, contract)
        for key, value in (("readings", {}), ("input", {}), ("tick", 100), ("epoch", 2)):
            changed = v.receipt(dict(frame, **{key: value}), contract)
            self.assertNotEqual(changed["lineage"], receipt["lineage"])
            self.assertNotEqual(changed["proof"], receipt["proof"])

    def test_quotient_and_dependencies(self):
        entry = dict(before=[2, 3, 4], after=[3, 4], refuted=[2], depends=[0],
                     invalidated=[], reuse="Explore",
                     projection=dict(evidence=dict(classes=[[["0"], [2]], [["1"], [3, 4]]]),
                                     plan=dict(selected=[1])))

        def project():
            return v.projection(entry, [2, 3, 4], 2, 1, [0], "projection")

        self.assertEqual(project(), [3, 4])
        for k, bad in (("before", [3, 4]), ("after", [4]), ("depends", []), ("refuted", [True])):
            original = entry[k]
            entry[k] = bad
            with self.assertRaises(ValueError):
                project()
            entry[k] = original
        entry["projection"]["evidence"]["classes"].reverse()
        with self.assertRaisesRegex(ValueError, "quotient"):
            project()

    def test_unseen_supply_needs_full_interval_consensus(self):
        cuts = [400, 800, 1600, 3200]
        self.assertEqual(v.forecast(cuts, 1200, [3, 4]), 1)
        self.assertEqual(v.forecast(cuts, 1200, [0, 1]), 0)
        self.assertIsNone(v.forecast(cuts, 1200, [2]))
        self.assertIsNone(v.forecast(cuts, 1200, list(range(5))))

    def test_compacted_slots_retain_original_probe_ids(self):
        version = v.VERSIONS[1]
        optimum = {"isolated": 477, "recovered": 0}
        report = dict(version=version, worlds=275, best=[None]*6 + [optimum])

        def candidate(index, allowed):
            first = (1 + index // 3) * 25
            branches = [dict(worlds=n, need=5 if allowed else 6)
                        for n in (first, 125 - first, 150)]
            proof = dict(version=version, remaining=6, optimum=optimum, need=6 if allowed else 7,
                         margin=0 if allowed else -1, score=optimum if allowed else None,
                         admissible=allowed, branches=branches)
            return dict(probe=index, n=5, worst=3, separated=12, methods=["Diversify"], cost=14387,
                        allocation=dict(parked=False, reserve=proof))

        options = dict(pool=[candidate(6, True)], excluded=[candidate(3, False)],
                       operators=[[["Diversify_v1", 220]], [["Diversify_v1", 220], ["pass_v1", 264]]],
                       forbidden=[[[0, 0], [1, 0]]])
        cert = dict(plan=dict(selected=[0, 1, 0], cost=14871, bound=14871))

        def check(o, index=6):
            choice = dict(alternatives=o, probe=index, methods=["Diversify"])
            v.selection(choice, cert, {3, 6}, v.layout(0, 0, False, "compact")[1],
                        {"brain": dict(live=list(range(5)), search=0)}, report, 6, {},
                        v.worlds(report), "choice")

        check(options)
        with self.assertRaisesRegex(ValueError, "selected probe"):
            check(options, 3)
        with self.assertRaisesRegex(ValueError, "candidate coverage"):
            check(dict(options, excluded=[]))
        bad = deepcopy(options)
        bad["pool"][0]["allocation"]["reserve"]["margin"] = -1
        with self.assertRaisesRegex(ValueError, "reserve"):
            check(bad)
        with self.assertRaisesRegex(ValueError, "compaction"):
            check(dict(options, pool=options["excluded"], excluded=options["pool"]))
        bad = deepcopy(options)
        bad["pool"][0]["allocation"]["reserve"]["branches"].reverse()
        with self.assertRaisesRegex(ValueError, "branches"):
            check(bad)

    def test_dual_does_not_conflate_scoped_and_transient(self):
        points = v.worlds({"worlds": 300})
        first = [v.branch(x, "brain", 1, True) for x in points]
        self.assertEqual([first.count(i) for i in range(4)], [50, 75, 150, 25])
        next_cut = [v.branch(x, "brain", 2, False) for x, b in zip(points, first) if b == 2]
        self.assertEqual([next_cut.count(i) for i in range(4)], [75, 50, 25, 0])

    def test_paired_loss_survives_compensating_win(self):
        undecided = dict(live=[0, 1], truth=0, observed=0, forecast=None, search=2,
                         steps=10, checks=5, refusals=0, conflicts=0, **{"class": None})
        solved = dict(undecided, live=[0], **{"class": 0})
        runs = {}
        for order, arm in product(v.ORDERS, v.ARMS):
            outcomes = dict.fromkeys(v.AXES, undecided)
            if order == (0, 0, False):
                outcomes["game" if arm == "scoped" else "3d"] = solved
            runs[(*order, arm)] = dict(outcomes=outcomes, spent=12)
        for comparison in v.summarize(runs)["paired"]["scoped"].values():
            self.assertFalse(protected(comparison))
            self.assertEqual(comparison["class"]["net"], 0)
            self.assertEqual(comparison["class"]["wins"], [["game", 0, 0, False]])
            self.assertEqual(comparison["class"]["losses"], [["3d", 0, 0, False]])
            self.assertEqual(comparison["lost_information"], [["3d", 0, 0, False]])


if __name__ == "__main__":
    unittest.main()
