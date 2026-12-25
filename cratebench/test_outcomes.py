"""Run from the repository root with python3 -m unittest cratebench.test_outcomes."""
import unittest

from cratebench.test import zago_outcomes


class TestOutcomes(unittest.TestCase):
    def test_padded_test_numbers_preserve_outcomes(self):
        results = zago_outcomes(
            """        PASS [   0.001s] ( 1/11) itoa (test test) test_i16_0
        FAIL [   0.002s] ( 9/11) itoa (lib) broken
        PASS [   0.003s] (11/11) itoa (test test) test_u64_max""",
            "itoa (lib): slow (ignored)",
        )
        self.assertEqual(results, {
            ("(test test)", "test_i16_0"): "ok",
            ("(lib)", "broken"): "FAILED",
            ("(test test)", "test_u64_max"): "ok",
            ("(lib)", "slow"): "ignored",
        })
