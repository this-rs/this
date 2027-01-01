"""Negative controls on the independent finite audit."""
import unittest

from finite_verify import check_run, verify


class Audit(unittest.TestCase):
    def setUp(self):
        self.case = ("transient", 0, False, (0, 0, 2))
        self.run = {
            "plan": ["brain/1", "game/2", "3d/1", "3d/0", "game/1", "brain/2"],
            "answers": [None, 0, 0, 0, 1, 0],
            "live": [[0, 1, 2], [0], [2]],
            "journal": "a" * 64, "steps": 1, "checks": 1,
        }

    def test_paid_refusal_does_not_remove_models(self):
        check_run(self.run, "learned", self.case, {})
        for change in ({"live": [[0], [0], [2]]}, {"answers": [0, 0, 0, 0, 1, 0]},
                       {"plan": ["brain/1"] * 6}, {"answers": [None, False, 0, 0, 1, 0]}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_run(dict(self.run, **change), "learned", self.case, {})

    def test_hidden_class_cannot_change_a_decision(self):
        choices = {}
        check_run(self.run, "learned", self.case, choices)
        # Both plans fit the answers. At the second purchase the only
        # evidence available to the policy is the very same refusal.
        self.run["plan"][1:3] = reversed(self.run["plan"][1:3])
        other = ("transient", 0, False, (1, 0, 2))
        check_run(self.run, "learned", other, {})
        with self.assertRaisesRegex(ValueError, "anticipation"):
            check_run(self.run, "learned", other, choices)

    def test_missing_world(self):
        with self.assertRaisesRegex(ValueError, "missing 1650"):
            verify(b"")


if __name__ == "__main__":
    unittest.main()
