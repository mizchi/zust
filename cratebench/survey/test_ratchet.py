import contextlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import ratchet
import survey


def row(name, status="builds", features="", first_error=""):
    return dict(id=name, name=name, version="1.0.0", features=features, status=status, first_error=first_error)


class RatchetTests(unittest.TestCase):
    def test_tighten_keeps_old_successes_and_only_adds_builds(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            ratchet.tighten(baseline, {"first": row("first"), "second": row("second", "blocked")})
            ratchet.tighten(baseline, {"first": row("first", "build-fail"), "third": row("third", features="std,alloc")})
            self.assertEqual(ratchet.read(baseline), {"first", "third[alloc,std]"})

    def test_success_elsewhere_cannot_offset_a_regression(self):
        crates = {"old": row("old", "build-fail", first_error="link failed"), "new": row("new")}
        self.assertEqual(ratchet.regressions({"old"}, crates), ["old 1.0.0: build-fail (link failed)"])

    def test_default_build_does_not_cover_an_extra_feature_profile(self):
        crates = {"name": row("name")}
        self.assertEqual(ratchet.regressions({"name[std]"}, crates), ["name[std]: missing from the current survey"])

    def test_verify_rejects_a_weakened_baseline(self):
        with TemporaryDirectory() as work:
            before, after = Path(work) / "base.txt", Path(work) / "head.txt"
            before.write_text("first\nsecond\n")
            after.write_text("first\n")
            args = SimpleNamespace(base=before)
            with patch.object(survey, "PASSING", after), self.assertRaisesRegex(SystemExit, "removed.*second"):
                survey.cmd_verify(args)

    def test_verify_rejects_duplicate_protected_profiles(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            baseline.write_text("name[alloc,std]\n")
            rows = [row("name", features="alloc,std"), row("name", features="std,alloc")]
            with (patch.object(survey, "PASSING", baseline),
                  patch.object(survey, "read_list", return_value=rows),
                  self.assertRaisesRegex(SystemExit, "Duplicate protected profile.*name")):
                survey.cmd_verify(SimpleNamespace(base=None))

    def test_failed_check_with_unattributed_diagnostics_does_not_build(self):
        cases = [
            ("unrecognized failure", "unrecognized failure"),
            ("error: crate `sample_v0_9_0`: mismatched types\nerror: 1 error in 1 crate",
             "sample_v0_9_0: mismatched types"),
        ]
        for diagnostic, first_error in cases:
            with self.subTest(diagnostic=diagnostic), TemporaryDirectory() as work:
                package = dict(id="sample", name="sample", version="1.0.0", source="registry",
                               targets=[dict(name="sample", kind=["lib"])], manifest_path=f"{work}/Cargo.toml")
                dependencies = [{"pkg": "sample", "dep_kinds": [{"kind": None}]}]
                metadata = dict(packages=[package], resolve=dict(root="probe", nodes=[
                    dict(id="probe", deps=dependencies), dict(id="sample", deps=[]),
                ]))
                output = {}
                with patch.object(survey, "sh", side_effect=[
                    (0, json.dumps(metadata), "", 0), (1, "", diagnostic, 0),
                ]) as run:
                    survey.probe_in(row("sample"), work, work, 1, False, output, {})
                self.assertEqual(run.call_count, 2)
                self.assertEqual(output["status"], "graph-fail")
                self.assertEqual(output["first_error"], first_error)

    def test_verify_checks_the_fresh_results_and_ignores_unprotected_profiles(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            baseline.write_text("name[std]\n")
            protected, unprotected = row("name", features="std"), row("name")
            args = SimpleNamespace(base=None, work=work, parallel=1)
            with (patch.object(survey, "PASSING", baseline),
                  patch.object(survey, "read_list", return_value=[protected, unprotected]),
                  patch.object(survey, "survey_work", return_value=work),
                  patch.object(survey, "run_probes", return_value=({"name": protected | {"status": "errors"}}, {}, 0)) as probes,
                  contextlib.redirect_stdout(io.StringIO()) as output,
                  self.assertRaises(SystemExit) as exit_code):
                survey.cmd_verify(args)
            probes.assert_called_once_with([protected], work, 1, False)
            self.assertEqual(exit_code.exception.code, 1)
            self.assertIn("name[std] 1.0.0: errors", output.getvalue())


if __name__ == "__main__":
    unittest.main()
