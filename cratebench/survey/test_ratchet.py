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


class WasmSurveyTests(unittest.TestCase):
    def test_survey_runs_wasm_profiles_and_skips_other_platforms(self):
        names = ("wasm-bindgen", "wit-bindgen", "windows-sys")
        rows = [row(name) | dict(kind="other-platform", rank=rank, downloads=0, category="other")
                for rank, name in enumerate(names, 1)]

        def probe(profile, work, jobs, tests):
            return survey.base(profile, kind="lib", status="builds", target=survey.WASM_TARGET), {}

        with (TemporaryDirectory() as work, patch.object(survey, "probe", side_effect=probe) as run,
              contextlib.redirect_stdout(io.StringIO())):
            crates, _, _ = survey.run_probes(rows, work, 1, False)
        self.assertCountEqual([call.args[0]["name"] for call in run.call_args_list], names[:2])
        for name in names[:2]:
            self.assertEqual((crates[name]["kind"], crates[name]["target"]), ("lib", survey.WASM_TARGET))
        self.assertEqual(crates["windows-sys"]["status"], "skipped")

    def test_wit_runtime_failure_does_not_count_as_building(self):
        profile = row("wit-bindgen") | dict(kind="other-platform", rank=1, downloads=0, category="other")

        def build(profile, directory, work, jobs, tests, result, packages):
            result["status"] = "builds"

        with (TemporaryDirectory() as work, patch.object(survey, "probe_in", side_effect=build),
              patch.object(survey, "sh", return_value=(1, "", "AssertionError: wrong result", 0)) as run):
            result, _ = survey.probe(profile, work, 1, False)
        self.assertEqual(run.call_args.args[0][0], "node")
        self.assertEqual((result["status"], result["first_error"]), ("runtime-fail", "AssertionError: wrong result"))


class NativeMacroSurveyTests(unittest.TestCase):
    def test_native_compiler_panic_counts_once_in_reports(self):
        message = "thread 'main' panicked at src/compiler.rs:1:2:\ncompiler invariant\nbacktrace note"
        profile = row("sample") | dict(rank=1, downloads=42, kind="proc-macro", category="other")
        result = survey.base(profile, probe="native-proc-macro")
        packages = {}
        with TemporaryDirectory() as work:
            package = dict(id="sample", name="sample", version="1.0.0", source="registry",
                           targets=[dict(name="sample", kind=["proc-macro"])], manifest_path=f"{work}/Cargo.toml")
            metadata = dict(packages=[package], resolve=dict(root="probe", nodes=[
                dict(id="probe", deps=[dict(pkg="sample", dep_kinds=[dict(kind=None)])]),
                dict(id="sample", deps=[]),
            ]))
            with patch.object(survey, "sh", side_effect=[
                (0, json.dumps(metadata), "", 0), (101, "", message, 0),
            ]):
                survey.probe_in(profile, Path(work), work, 1, False, result, packages)
        self.assertEqual(result["status"], "panic")
        self.assertIn("compiler invariant", result["first_error"])
        report = dict(crates={"sample": result}, packages=packages)
        self.assertEqual(survey.summarize(report)["n_err"], 1)
        [(kind, counts)] = survey.kinds(report)
        self.assertIn("compiler invariant", kind)
        self.assertEqual(counts["errors"], 1)
        for package_errors in (packages, {}):
            [fix] = survey.fixes(dict(report, packages=package_errors))
            self.assertIn("compiler invariant", fix["example"])
            self.assertEqual(fix["errors"], 1)
            self.assertEqual(fix["alone"], ["sample"])

    def test_consumer_requires_a_native_worker_and_successful_execution(self):
        cases = [
            ("proc-macro helper built by rustc", None, "build-fail"),
            ("proc-macro worker sample built by zustc: 1.00 ms", 1, "runtime-fail"),
            ("proc-macro worker sample from the store: 1.00 ms", 0, "builds"),
        ]
        for trace, exit_code, status in cases:
            with self.subTest(status=status), TemporaryDirectory() as temp:
                directory = Path(temp)
                results = [(0, "", trace, 0)]
                if exit_code is not None:
                    results.append((exit_code, "", "incorrect result" if exit_code else "", 0))
                result = {}
                with patch.object(survey, "sh", side_effect=results) as run:
                    survey.probe_macro_consumer(row("sample"), directory, 1, result, "sample")
                self.assertEqual(result["status"], status)
                self.assertEqual(run.call_count, len(results))
                self.assertIn("zustc", run.call_args_list[0].args[0])
                if exit_code is not None:
                    self.assertEqual(run.call_args.args[0], [str(directory / "target/zust/debug/probe-sample")])

    def test_measured_macro_profiles_are_counted_and_protected(self):
        default = row("displaydoc") | dict(kind="lib", rank=106, downloads=100, category="other")
        probed = survey.base(default, status="builds")
        skipped = survey.base(default | {"name": "unmeasured", "kind": "proc-macro"})
        self.assertEqual(probed["kind"], "proc-macro")
        self.assertEqual(probed["target"], survey.TARGET)
        self.assertIsNone(survey.macro_source(default | {"features": "extra"}))
        summary = survey.summarize({"crates": {"displaydoc": probed, "unmeasured": skipped}, "packages": {}})
        self.assertEqual(summary["C"], [probed])
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            ratchet.tighten(baseline, {"displaydoc": probed})
            self.assertEqual(ratchet.read(baseline), {"displaydoc"})
            result = {"displaydoc": probed | {"status": "runtime-fail"}}
            self.assertEqual(ratchet.regressions(ratchet.read(baseline), result), ["displaydoc 1.0.0: runtime-fail"])


class IssueRuleTests(unittest.TestCase):
    def rules(self, text):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        path = Path(work.name) / "issues.tsv"
        path.write_text(text)
        self.enterContext(patch.object(survey, "ISSUES", str(path)))
        survey.issue_rules.cache_clear()
        self.addCleanup(survey.issue_rules.cache_clear)

    def test_a_closed_issue_names_the_fix_without_tracking_it(self):
        self.rules("# a comment\nopen one\t28\tan open fix\nclosed one\t(256)\ta closed fix\nnone yet\t\ta fix to file\n")
        self.assertEqual(survey.fix_of("the open one", None, {}), ("an open fix", 28, None))
        self.assertEqual(survey.fix_of("the closed one", None, {}), ("a closed fix", None, 256))
        self.assertEqual(survey.fix_of("none yet here", None, {}), ("a fix to file", None, None))
        self.assertEqual(survey.issue_cell(dict(issue=28, closed=None)), "#28")
        self.assertEqual(survey.issue_cell(dict(issue=None, closed=256)), "— (closed #256)")
        self.assertEqual(survey.issue_cell(dict(issue=None, closed=256), "u/", "none yet"), "none yet (closed [#256](u/256))")
        self.assertEqual(survey.issue_cell(dict(issue=None, closed=None), "u/", "none yet"), "none yet")

    def test_an_issue_column_must_be_a_number_a_closed_number_or_empty(self):
        self.rules("bad\t#12\ta fix\n")
        with self.assertRaises(ValueError):
            survey.issue_rules()

    def test_the_repository_file_parses(self):
        survey.issue_rules.cache_clear()
        self.addCleanup(survey.issue_rules.cache_clear)
        self.assertTrue(survey.issue_rules())

    def test_the_repository_file_names_the_issues_of_reqwests_errors(self):
        # (errors of the survey on 0ba34d1, each with its issue: open N, or (None, N) for a closed one)
        survey.issue_rules.cache_clear()
        self.addCleanup(survey.issue_rules.cache_clear)
        cases = [
            ("tokio-util-0.7.20/src/lib.rs:25:67304: no method named `poll_next` found for "
             "`tokio_util__codec__framed_impl__FramedImpl<&[u8], tokio_util__codec__lines_codec__LinesCodec, "
             "tokio_util__codec__framed_impl__ReadFrame>`", (None, 2087)),
            ("src/main.rs:8:7: no method named `borrow_mut` found for `F`", (None, 2087)),
            ("src/main.rs:5:24: no method `borrow_mut` on type `u8`", (None, 2087)),
            ("src/main.rs:3:9: no method named `borrow_mut` found for `RefCell<u8>`", (None, 256)),
            ("h2-0.4.21/src/proto/connection.rs:348:87: moving a captured value out of a closure is not supported", 2088),
            ("h2-0.4.21/src/proto/streams/streams.rs:1795:18: mismatched types: expected "
             "`&mut h2__proto__streams__buffer__Buffer<h2__frame__Frame<_>>`, found `&mut MutexGuard<"
             "h2__proto__streams__buffer__Buffer<h2__frame__Frame<hyper__proto__h2__SendBuf<bytes__bytes__Bytes>>>>`", (None, 2089)),
            ("h2-0.4.21/src/proto/connection.rs:166:1752: type annotations needed for `Option<..>`", (None, 2090)),
            ("h2-0.4.21/src/codec/framed_write.rs:248:44: calls on a value of an opaque type (`impl Trait`) reached in "
             "this form (a closure's result, a pattern's binding, a method's result) are not supported for "
             "`impl<T> bytes__buf__buf_mut__BufMut for &T` (#144)", 144),
        ]
        for msg, want in cases:
            _, num, closed = survey.fix_of(msg, None, {})
            self.assertEqual((num, closed) if isinstance(want, tuple) else num, want, msg)


if __name__ == "__main__":
    unittest.main()
