"""Small deterministic tests for MMS timing, masks and oriented surface integrals."""

import unittest

import numpy as np
from prepare import EPSILON, MU, average, faces, pair


class ReductionTests(unittest.TestCase):
    def test_linear_integral_rate_and_quality(self):
        time = np.arange(6.0)
        data = (3 * time + 2)[:, None]
        valid = time != 3
        out = average(time, data, valid, np.array([0.25, 1.5, 2.0, 4.0, 5.0]), 1.1)
        np.testing.assert_allclose(out[:, 0], [1, 1, 0, 1])
        np.testing.assert_allclose(out[:, 1], [4.625, 7.25, 11, 15.5])
        np.testing.assert_allclose(out[:, 2], 3.0)
        with self.assertRaises(ValueError):
            average(time, data, valid, [-0.1, 1.0], 1.1)
        self.assertEqual(average(time, data, valid, [0.0, 2.0], 0.9)[0, 0], 0.0)

    def test_missing_data_does_not_count_as_agreement(self):
        self.assertIsNone(pair(np.array([]), np.array([])))
        result = pair(np.zeros(3), np.ones(3))
        self.assertIsNone(result["normalized"])
        self.assertIsNone(result["cosine"])
        self.assertEqual(result["residual"], 1.0)

    def test_triangle_units_sign_and_masks(self):
        # E_y = 2x, B_y = 3x. Face 123 is in z=0. Supply nonzero
        # displacement current and mask the fourth electric field.
        r = np.array([[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]]])
        x = r[:, :, 0]
        zeros = np.zeros_like(x)

        def field(y, z):
            return np.stack((zeros, y + zeros, z + zeros), axis=2)

        d = {
            "pos": r,
            "e": field(2 * x, 0),
            "b": field(3 * x, 0),
            "db": field(0, -2000),
            "de": field(0, 1e6),
            "j": field(0, 3e-3 / MU - EPSILON * 1e12),
            "fields_ok": np.array([[True, True, True, False]]),
            "fpi_ok": np.ones((1, 4), dtype=bool),
        }
        for perm in [[0, 1, 2, 3], [1, 0, 2, 3]]:
            f = faces({key: a[:, perm] for key, a in d.items()})
            for law in ("faraday", "ampere"):
                self.assertAlmostEqual(f["123"][law]["normalized"], 0.0)
                self.assertAlmostEqual(f["123"][law]["cosine"], 1.0)
                self.assertIsNone(f["124"][law])
        d["fpi_ok"][0, 2] = False
        f = faces(d)["123"]
        self.assertEqual(f["fields"], 1)
        self.assertIsNone(f["ampere"])
        d["db"] *= -1
        self.assertAlmostEqual(faces(d)["123"]["faraday"]["normalized"], 2.0)


if __name__ == "__main__":
    unittest.main()
