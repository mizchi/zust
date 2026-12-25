import unittest

from ratchet import compare, counts


class RatchetTests(unittest.TestCase):
    def test_complete_report(self):
        before = counts(1, "error: crate `x`: first\nerror: crate `x`: next\n"
                           "warning: crate `y` not checked: its dependency `x` could not be read or expanded\n"
                           "error: 2 errors in 1 crate\n")
        self.assertEqual(before, {"errors": {"x": 2}, "blocked": ["y"]})
        after = counts(0, "    Finished checking 2 crates in 1.20s (zustc)\n")
        compare(before, after)
        with self.assertRaisesRegex(ValueError, "newly blocked"):
            compare(after, before)

    def test_unrelated_improvements_do_not_mask_regressions(self):
        before = {"errors": {"x": 5}, "blocked": []}
        after = counts(1, "error: crate `y`: diagnostic\nerror: 1 error in 1 crate\n")
        with self.assertRaisesRegex(ValueError, "y has 1"):
            compare(before, after)

    def test_aborted_checks_cannot_lower_the_baseline(self):
        for status, log in [(0, ""), (1, "error: failed to load workspace"),
                            (1, "error: crate `x`: one\nerror: 2 errors in 1 crate\n"),
                            (101, "error: crate `x`: one\nerror: 1 error in 1 crate\n")]:
            with self.assertRaises(ValueError):
                counts(status, log)

    def test_bundle_stage(self):
        compare({"stage": 1}, {"stage": 2})
        with self.assertRaisesRegex(ValueError, "stage 2 to 1"):
            compare({"stage": 2}, {"stage": 1})


if __name__ == "__main__":
    unittest.main()
