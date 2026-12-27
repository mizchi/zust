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


def row(name, status="builds", features="", first_error="", rank=1, kind="lib"):
    return dict(id=name, name=name, version="1.0.0", features=features, status=status, first_error=first_error,
                rank=rank, kind=kind)


def ranked(n, failing=(), skipped=()):
    """crates ranked 1 to n: those of `failing` do not build, those of `skipped` are proc macros without a probe"""
    crates = {}
    for rank in range(1, n + 1):
        name = f"c{rank}"
        if rank in skipped:
            crates[name] = row(name, "skipped", rank=rank, kind="proc-macro")
        else:
            crates[name] = row(name, "errors" if rank in failing else "builds", rank=rank)
    return crates


class RatchetTests(unittest.TestCase):
    def test_tighten_keeps_old_successes_and_only_adds_builds(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            # (the top 1, then a profile after the list's top: extra.tsv's, protected once it builds)
            ratchet.tighten(baseline, {"first": row("first"), "second": row("second", "blocked", rank=2)}, 1)
            self.assertEqual(ratchet.load(baseline), (1, {"first"}))
            ratchet.tighten(baseline, {"first": row("first", "build-fail"), "second": row("second", rank=2),
                                       "third": row("third", "blocked", rank=3),
                                       "fourth": row("fourth", features="std,alloc", rank=4)}, 3)
            self.assertEqual(ratchet.load(baseline), (1, {"first", "fourth[alloc,std]"}))

    def test_the_tier_rises_by_steps_while_every_measured_profile_builds(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            crates = ranked(250, failing={230}, skipped={150})
            ratchet.tighten(baseline, crates, 250)
            top, passing = ratchet.load(baseline)
            self.assertEqual(top, 200)
            # (the tier's profiles that build, not the proc macro without a probe; past the tier, measured only)
            self.assertEqual(passing, {f"c{rank}" for rank in range(1, 201) if rank != 150})
            crates["c230"]["status"] = "builds"
            ratchet.tighten(baseline, crates, 250)
            self.assertEqual(ratchet.load(baseline)[0], 250)
            self.assertIn("c249", ratchet.read(baseline))

    def test_the_tier_never_goes_down(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            ratchet.write(baseline, 200, {"c1"})
            crates = ranked(300, failing={1, 150, 250})
            ratchet.tighten(baseline, crates, 300)
            self.assertEqual(ratchet.load(baseline)[0], 200)
            self.assertIn("c1", ratchet.read(baseline))
            self.assertNotIn("c150", ratchet.read(baseline))
            # (what tightening keeps, the check fails on: the listed profile, and the tier's that does not build)
            self.assertEqual(ratchet.regressions(ratchet.read(baseline), crates, 200),
                             ["c1 1.0.0: errors", "c150 1.0.0: errors (rank 150, in the required top 200)"])

    def test_a_tier_profile_that_does_not_build_fails_even_when_unlisted(self):
        crates = ranked(150, failing={120, 140})
        self.assertEqual(ratchet.regressions({"c1"}, crates, 130),
                         ["c120 1.0.0: errors (rank 120, in the required top 130)"])
        self.assertEqual(ratchet.regressions({"c1"}, crates, 100), [])
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertFalse(ratchet.report({"c1"}, crates, 130))
        self.assertIn("129/130 protected profiles build", output.getvalue())

    def test_the_baseline_reads_its_tier_and_profiles(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            baseline.write_text("# a comment\nname\ntop 300\nother[std]\n")
            self.assertEqual(ratchet.load(baseline), (300, {"name", "other[std]"}))
            baseline.write_text("name\n")
            self.assertEqual(ratchet.load(baseline), (0, {"name"}))
            ratchet.write(baseline, 400, {"b", "a"})
            self.assertEqual(ratchet.load(baseline), (400, {"a", "b"}))
            self.assertTrue(baseline.read_text().startswith("#"))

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

    def test_verify_rejects_a_lowered_tier(self):
        with TemporaryDirectory() as work:
            before, after = Path(work) / "base.txt", Path(work) / "head.txt"
            before.write_text("top 400\nfirst\n")
            after.write_text("top 300\nfirst\n")
            with (patch.object(survey, "PASSING", after),
                  self.assertRaisesRegex(SystemExit, "went down from the top 400 to the top 300")):
                survey.cmd_verify(SimpleNamespace(base=before))

    def test_verify_probes_the_required_tier_and_the_listed_profiles(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            baseline.write_text("top 2\nfirst\nextra[std]\n")
            rows = [row("first"), row("second", rank=2), row("third", rank=3), row("windows", rank=2, kind="other-platform"),
                    row("extra", features="std", rank=4)]
            args = SimpleNamespace(base=None, work=work, parallel=1)
            results = {r["id"]: r for r in rows[:3]} | {"extra": rows[4]}
            results["second"] = rows[1] | {"status": "blocked"}
            with (patch.object(survey, "PASSING", baseline),
                  patch.object(survey, "read_list", return_value=rows),
                  patch.object(survey, "n_top", return_value=3),
                  patch.object(survey, "survey_work", return_value=work),
                  patch.object(survey, "run_probes", return_value=(results, {}, 0)) as probes,
                  contextlib.redirect_stdout(io.StringIO()) as output,
                  self.assertRaises(SystemExit) as exit_code):
                survey.cmd_verify(args)
            probes.assert_called_once_with([rows[0], rows[1], rows[4]], work, 1, False)
            self.assertEqual(exit_code.exception.code, 1)
            self.assertIn("second 1.0.0: blocked (rank 2, in the required top 2)", output.getvalue())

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


class ReportTests(unittest.TestCase):
    def results(self):
        crates = ranked(250, failing={230}, skipped={150})
        crates["extra"] = row("extra", features="std", rank=251)
        for c in crates.values():
            c.update(downloads=1, category="other", errors=0, blocked_by=[])
        return dict(date="2026-12-20 00:00 UTC", commit="abc1234", seconds=60, top=250, crates=crates, packages={})

    def test_the_ranks_show_the_required_tier_and_the_next(self):
        res = self.results()
        rt = dict(top=100, next=200, step=100, protected=1, listed=250)
        tiers = survey.rank_tiers(res, rt)
        self.assertEqual([(t["label"], t["measured"], t["builds"], t["ratchet"]) for t in tiers],
                         [("1–100", 100, 100, "required"), ("101–200", 99, 99, "required from this survey"),
                          ("201–250", 50, 49, "next: 1 of 50 to fix"), ("extra.tsv", 1, 1, "required once they build")])
        sentence = survey.tier_sentence(res, rt)
        self.assertIn("every measured crate of the top 200 builds (199 of 199)", sentence)
        self.assertIn("raises it from the top 100", sentence)
        self.assertIn("the top 250, needs 1 more of its 50", sentence)

    def test_history_gains_the_tier_column(self):
        with TemporaryDirectory() as work:
            history, baseline = Path(work) / "history.tsv", Path(work) / "passing.txt"
            history.write_text("# date\tcommit\tsurveyed\n2026-11-26 15:59 UTC\t5498281e\t273\n")
            ratchet.write(baseline, 100, {"c1"})
            with (patch.object(survey, "HISTORY", str(history)), patch.object(survey, "PASSING", baseline),
                  patch.object(survey, "DOC", str(Path(work) / "doc.md")), patch.object(survey, "TODO", str(Path(work) / "todo.md")),
                  contextlib.redirect_stdout(io.StringIO())):
                derived = survey.write_report(self.results(), True)
            lines = history.read_text().splitlines()
            self.assertTrue(lines[0].endswith("\tpackages_with_errors\trequired_top"))
            self.assertEqual(lines[1], "2026-11-26 15:59 UTC\t5498281e\t273")
            self.assertEqual(lines[2].split("\t")[-1], "200")
            self.assertEqual(derived["ratchet"], dict(top=100, next=200, step=100, protected=1, listed=250))
            self.assertIn("## By rank", (Path(work) / "doc.md").read_text())

    def test_unbuildable_and_other_platform_rows_are_not_probed(self):
        self.assertTrue(survey.probed(row("a")))
        self.assertFalse(survey.probed(row("b", kind="other-platform")))
        self.assertFalse(survey.probed(row("c", kind=survey.UNBUILDABLE)))
        self.assertTrue(survey.probed(row("wasm-bindgen", kind="other-platform")))



class DependencyTests(unittest.TestCase):
    """low <- mid <- app (mid's crate and app need low); opt is an optional dependency of mid that only y's graph has"""
    GRAPH = {"app 1.0.0": {"mid 1.0.0"}, "mid 1.0.0": {"low 1.0.0", "opt 1.0.0"}, "low 1.0.0": set(),
             "opt 1.0.0": set(), "y 1.0.0": {"opt 1.0.0"}, "c 1.0.0": set()}

    def results(self):
        crates = {}
        for name, rank, status, blocked in [("x1", 1, "builds", []), ("x2", 2, "builds", []),
                                            ("mid", 3, "errors", ["low 1.0.0"]), ("c", 4, "errors", []),
                                            ("app", 5, "blocked", ["mid 1.0.0", "low 1.0.0"]),
                                            ("y", 6, "blocked", ["opt 1.0.0"]), ("other", 6, "build-fail", [])]:
            crates[name] = dict(row(name, status, first_error="err", rank=rank), downloads=1, category="other",
                                errors=0, blocked_by=blocked)
        err = lambda n: dict(errors=[f"src/lib.rs:1:1: mismatched types: expected `A`, found `B{n}`"] * n, lines=10)
        return dict(date="2026-12-20 00:00 UTC", commit="abc1234", seconds=60, top=6, crates=crates,
                    packages={"low 1.0.0": err(1), "mid 1.0.0": err(2), "c 1.0.0": err(1), "opt 1.0.0": err(3)})

    def test_needs_lists_the_packages_with_errors_own_first(self):
        nd = survey.needs(self.results())
        self.assertEqual(nd, {"mid": ["mid 1.0.0", "low 1.0.0"], "c": ["c 1.0.0"], "app": ["mid 1.0.0", "low 1.0.0"],
                              "y": ["opt 1.0.0"], "other": ["other (build-fail)"]})

    def test_a_package_is_under_another_only_when_every_graph_with_it_has_both(self):
        with patch.object(survey, "lock_graph", lambda: self.GRAPH):
            under = survey.under(self.results())
            deps = survey.dependencies(self.results())
        self.assertEqual(under["mid 1.0.0"], ["low 1.0.0"])
        self.assertEqual(under["low 1.0.0"], [])
        self.assertEqual([(r["package"], r["holds_back"], r["builds_with_under"]) for r in deps],
                         [("low 1.0.0", ["mid", "app"], []), ("mid 1.0.0", ["app"], ["mid", "app"]),
                          ("opt 1.0.0", ["y"], ["y"])])

    def test_the_next_tier_is_fixed_a_crate_at_a_time_fewest_packages_first(self):
        res = self.results()
        plan = survey.tier_plan(res, 2, 4)
        self.assertEqual([(st["crate"], [f["package"] for f in st["fix"]], st["builds"]) for st in plan],
                         [("c", ["c 1.0.0"], ["c"]), ("mid", ["mid 1.0.0", "low 1.0.0"], ["mid"])])
        rt = dict(top=2, next=2, step=2, protected=0, listed=6)
        self.assertEqual(survey.next_tier(rt), (2, 4))
        self.assertEqual(survey.to_raise(res, rt), [dict(top=4, crates=2, packages=3), dict(top=6, crates=5, packages=5)])
        # (a last tier shorter than a step)
        self.assertEqual(survey.tiers_after(dict(rt, step=4)), [4, 6])
        self.assertEqual(survey.next_tier(dict(rt, top=6, next=6)), (6, 6))

    def test_the_report_has_the_plan_and_the_dependencies(self):
        with TemporaryDirectory() as work:
            baseline = Path(work) / "passing.txt"
            ratchet.write(baseline, 2, {"x1", "x2"})
            with (patch.object(survey, "PASSING", baseline), patch.object(survey, "lock_graph", lambda: self.GRAPH),
                  patch.object(ratchet, "STEP", 2),
                  patch.object(survey, "DOC", str(Path(work) / "doc.md")), patch.object(survey, "TODO", str(Path(work) / "todo.md")),
                  patch.object(survey, "missing", lambda res: []), contextlib.redirect_stdout(io.StringIO())):
                derived = survey.write_report(self.results(), False)
            doc = (Path(work) / "doc.md").read_text()
        self.assertIn("### The next tier, the top 4, in the order to fix it", doc)
        self.assertIn("| 2 | mid | 3 | mid 1.0.0 (2), low 1.0.0 (1) |", doc)
        self.assertIn("| 3–4 | 2 | 0 | 0.0% | top 4: 2 / 4 (50.0%) | next: 2 of 2 to fix | 2 crates, 3 packages |", doc)
        self.assertIn("1 with errors in their own code only, 2 in their dependencies only, 1 in both, and 1 that zago", doc)
        self.assertIn("| 5–6 | 3 | 0 | 0.0% | top 6: 2 / 7 (28.6%) | measured only | 5 crates, 5 packages |", doc)
        self.assertEqual([st["crate"] for st in derived["next_tier_steps"]], ["c", "mid"])
        self.assertEqual(derived["dependencies"][0]["package"], "low 1.0.0")


class ListTests(unittest.TestCase):
    def test_extend_keeps_the_listed_crates_and_adds_the_next_ones(self):
        with TemporaryDirectory() as work:
            listed, extra = Path(work) / "crates.tsv", Path(work) / "extra.tsv"
            listed.write_text("# The top 2 crates of crates.io by recent downloads (the last 90 days) on 2026-11-26, then\n"
                              "1\ta\t1.0.0\t90\tlib\ttext\t\n2\tb\t2.0.0\t80\tlib\tnumeric\t\n"
                              "3\tx\t1.0.0\t5\tlib\tembedded\tstd\n4\ty\t3.0.0\t4\tlib\tembedded\t\n")
            extra.write_text("# name, features, category, why\nx\tstd\tembedded\twhy\ny\t-\tembedded\twhy\n")
            ranked = [dict(name=n, max_stable_version="9.0.0", recent_downloads=d)
                      for n, d in [("a", 99), ("c", 70), ("b", 88), ("y", 60), ("d", 50)]]

            def api(path):
                if path.startswith("crates?"):
                    return {"crates": ranked if "page=1" in path else []}
                return {"crate": {"categories": [], "max_stable_version": "9.9.9", "recent_downloads": 1}}

            with (patch.object(survey, "LIST", str(listed)), patch.object(survey, "HERE", work),
                  patch.object(survey, "api", side_effect=api), contextlib.redirect_stdout(io.StringIO())):
                survey.cmd_list(SimpleNamespace(top=4, extend=True))
                spans = survey.list_spans()
            lines = listed.read_text().splitlines()
            # (the listed crates as they were; the next ones in the order of their downloads; y, now in the top 4 with
            #  extra.tsv's profile, keeps its version there; x[std] keeps its version after the top 4)
            self.assertEqual([line.split("\t")[:4] for line in lines[1:]],
                             [["1", "a", "1.0.0", "90"], ["2", "b", "2.0.0", "80"], ["3", "c", "9.0.0", "70"],
                              ["4", "y", "3.0.0", "60"], ["5", "x", "1.0.0", "5"]])
            self.assertTrue(lines[0].startswith("# The top 4 crates"))
            self.assertEqual(spans[0], (1, 2, "2026-11-26"))
            self.assertEqual(spans[1][:2], (3, 4))


class LockTests(unittest.TestCase):
    def test_semver_lines(self):
        self.assertEqual(survey.semver_line("1.2.3+spec-1.1.0"), ("1",))
        self.assertEqual(survey.semver_line("0.4.1"), ("0", "4"))
        self.assertEqual(survey.semver_line("0.0.3"), ("0", "0", "3"))

    def test_a_probe_takes_the_lock_it_was_resolved_in(self):
        with TemporaryDirectory() as work:
            first, second = Path(work) / "Cargo.lock", Path(work) / "Cargo-2.lock"
            probe = '[[package]]\nname = "probe-{}"\nversion = "0.0.0"\n'
            first.write_text("version = 4\n\n" + probe.format("a"))
            second.write_text("version = 4\n\n" + probe.format("b") +
                              '\n[[package]]\nname = "probe-c"\nversion = "1.0.0"\nsource = "registry+x"\n')
            survey.lock_probes.cache_clear()
            self.addCleanup(survey.lock_probes.cache_clear)
            with patch.object(survey, "LOCK", str(first)), patch.object(survey, "HERE", work):
                self.assertEqual(survey.lock_layers(), [str(first), str(second)])
                got = {name: survey.lock_of(row(name)) for name in "abc"}
            self.assertEqual(got, {"a": str(first), "b": str(second), "c": str(first)})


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
    def test_native_wasm_macro_consumer_is_separate_from_the_published_survey(self):
        profile = row("wasm-bindgen-macro", kind="other-platform") | dict(downloads=1, category="other")
        self.assertNotIn("probe", survey.base(profile))
        self.assertEqual(survey.base(profile | {"native": True})["probe"], "native-proc-macro")

    def test_native_requires_workers_for_host_and_wasm(self):
        for target in (survey.TARGET, survey.WASM_TARGET):
            flags = survey.probe_flags({"native": True}, target, 2)
            self.assertEqual(flags[flags.index("--proc-macro-compiler") + 1], "zustc")
            self.assertNotIn("rustc", flags)
            self.assertEqual("--target" in flags, target == survey.WASM_TARGET)
            self.assertNotIn("--build-script-compiler", flags)
            strict = survey.probe_flags({"native": True, "zustc_scripts": True}, target, 2)
            self.assertEqual(strict[strict.index("--build-script-compiler") + 1], "zustc")
            self.assertEqual(strict[strict.index("--proc-macro-compiler") + 1], "zustc")
        self.assertIn("rustc", survey.probe_flags({}, survey.WASM_TARGET, 2))

    def test_build_scripts_in_proc_macro_consumers(self):
        for strict in (False, True):
            with self.subTest(strict=strict), TemporaryDirectory() as work:
                with patch.object(survey, "sh", return_value=(1, "", "error: example", 0)) as run:
                    survey.probe_macro_consumer(row("sample") | {"zustc_scripts": strict}, Path(work), 1, {}, "sample")
                command = run.call_args.args[0]
                self.assertEqual("--build-script-compiler" in command, strict)
                if strict:
                    self.assertEqual(command[command.index("--build-script-compiler") + 1], "zustc")

    def test_native_counts_skips_as_failures_and_attempts_other_platforms(self):
        rows = [row("windows-sys", kind="other-platform") | dict(downloads=1, category="other")]
        args = SimpleNamespace(top=1, work=None, parallel=1, zustc_scripts=True)
        with (TemporaryDirectory() as work, patch.object(survey, "survey_work", return_value=work),
              patch.object(survey, "read_list", return_value=rows),
              patch.object(survey, "probe", return_value=(survey.base(rows[0]), {})) as run,
              contextlib.redirect_stdout(io.StringIO())):
            with self.assertRaisesRegex(SystemExit, "windows-sys"):
                survey.cmd_native(args)
            self.assertTrue(run.call_args.args[0]["native"])
            self.assertTrue(run.call_args.args[0]["zustc_scripts"])
            args.top = 2
            with self.assertRaisesRegex(SystemExit, "distinct probe"):
                survey.cmd_native(args)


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
            ratchet.tighten(baseline, {"displaydoc": probed}, 300)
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
