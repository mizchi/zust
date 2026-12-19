"""Tests of scripts/ci_test_order.py (python3 -m unittest discover -s scripts -p 'test_ci_test_order.py')"""

import argparse
import contextlib
import io
import os
import subprocess
import tempfile
import unittest

import ci_test_order as order

# (nextest's lines as CI shows them: colored, the count of the test in the run)
LOG = """\
\x1b[32m        PASS\x1b[0m [   0.512s] (   1/1058) zustc::check a_passing_test
        FAIL [  91.762s] (   2/1058) zustc::ast_codegen acg_like_rustc::part_4
        SLOW [> 60.000s] (\u2500\u2500\u2500\u2500\u2500) zustc::cranelift_backend cranelift_backend_matches_minclif::part_3
     TIMEOUT [ 300.003s] zago::zago a_test_that_hangs
     SIGSEGV [   0.101s] (   5/1058) zustc::check a_crash
     SIGTERM [   2.000s] (   6/1058) zustc::check stopped_by_the_cancel
        FAIL [   0.300s] (   7/1058) zustc::check flaky_then_fixed
        PASS [   0.300s] (   8/1058) zustc::check flaky_then_fixed
     Summary [ 334.216s] 1058 tests run: 1054 passed (7 slow), 4 failed, 1058 skipped
        FAIL [  91.762s] (   2/1058) zustc::ast_codegen acg_like_rustc::part_4
error: test run failed
"""


def write(dir, name, text):
    path = os.path.join(dir, name)
    with open(path, "w") as f:
        f.write(text)
    return path


def read(path):
    with open(path) as f:
        return f.read()


def quiet(f, *args):
    with contextlib.redirect_stdout(io.StringIO()):
        return f(*args)


class Results(unittest.TestCase):
    def test_reads_what_each_test_ended_with(self):
        with tempfile.TemporaryDirectory() as d:
            got = order.results(write(d, "log", LOG))
        self.assertEqual(got, {
            ("zustc::check", "a_passing_test"): True,
            ("zustc::ast_codegen", "acg_like_rustc::part_4"): False,
            ("zago::zago", "a_test_that_hangs"): False,
            ("zustc::check", "a_crash"): False,
            ("zustc::check", "flaky_then_fixed"): True,
        })

    def test_an_empty_log_has_no_results(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(order.results(write(d, "log", "")), {})


class Record(unittest.TestCase):
    def run_record(self, d, prev, log, listed=None):
        a = argparse.Namespace(prev=[write(d, "prev", prev)], log=[write(d, "log", log)],
                               list=listed and write(d, "list", listed), out=os.path.join(d, "out", "p1.txt"))
        quiet(order.record, a)
        return read(a.out).splitlines()

    def test_keeps_failures_and_what_did_not_run_again(self):
        with tempfile.TemporaryDirectory() as d:
            got = self.run_record(d, "zustc::check a_passing_test\nzustc::check not_run_this_time\n", LOG)
        self.assertEqual(got, [
            "zago::zago a_test_that_hangs",
            "zustc::ast_codegen acg_like_rustc::part_4",
            "zustc::check a_crash",
            "zustc::check not_run_this_time",
        ])

    def test_drops_a_failure_that_left_the_half(self):
        with tempfile.TemporaryDirectory() as d:
            got = self.run_record(d, "zustc::check moved_away\nzustc::check still_here\n", "",
                                  "zustc::check still_here\n")
        self.assertEqual(got, ["zustc::check still_here"])

    def test_keeps_a_failure_of_a_colored_list(self):
        with tempfile.TemporaryDirectory() as d:
            got = self.run_record(d, "zustc::check still_here\n", "", COLORED_LIST)
        self.assertEqual(got, ["zustc::check still_here"])


# (`cargo nextest list --message-format oneline` as CI writes it, with CARGO_TERM_COLOR=always)
COLORED_LIST = """\
\x1b[35;1mzago\x1b[0m \x1b[36mbuild_script::tests\x1b[0m\x1b[36m::\x1b[0m\x1b[34;1mcfg_values\x1b[0m
\x1b[35;1mzustc::check\x1b[0m \x1b[34;1mstill_here\x1b[0m
"""


class Tests(unittest.TestCase):
    def test_reads_a_colored_list(self):
        with tempfile.TemporaryDirectory() as d:
            got = order.read_tests(write(d, "list", COLORED_LIST))
        self.assertEqual(got, [("zago", "build_script::tests::cfg_values"), ("zustc::check", "still_here")])


class Long(unittest.TestCase):
    def test_the_tests_nextest_starts_first_are_long(self):
        long = order.long_tests(os.path.join(order.ROOT, ".config", "nextest.toml"))
        self.assertTrue(order.is_long("cranelift_backend_matches_minclif::part_3", long))
        self.assertTrue(order.is_long("security_regressions", long))
        self.assertFalse(order.is_long("check_takes_io_shapes", long))
        self.assertFalse(order.is_long("part_3_of_something", long))


class Edited(unittest.TestCase):
    def git(self, d, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=d, check=True,
                       capture_output=True)

    def test_names_the_fns_whose_lines_changed(self):
        before = ("fn helper() {}\n\n#[test]\nfn kept() {\n    helper();\n}\n\n#[test]\nfn edited() {\n    assert!(true);\n}\n\n"
                  "mod m {\n    #[test]\n    fn inner() {\n        let x = 1;\n    }\n}\n")
        after = before.replace("assert!(true)", "assert!(1 == 1)").replace("        let x = 1;\n", "")
        with tempfile.TemporaryDirectory() as d:
            self.git(d, "init", "-q")
            os.makedirs(os.path.join(d, "tests"))
            write(d, "tests/a.rs", before)
            write(d, "notes.txt", "x\n")
            self.git(d, "add", ".")
            self.git(d, "commit", "-qm", "one")
            write(d, "tests/a.rs", after)
            write(d, "tests/new.rs", "#[test]\nfn added() {}\n")
            write(d, "notes.txt", "y\n")
            self.git(d, "add", ".")
            self.git(d, "commit", "-qm", "two")
            got = order.edited_fns("HEAD^1", d)
        self.assertEqual(got, {"tests/a.rs": {"edited", "inner"}, "tests/new.rs": {"added"}})


class Choose(unittest.TestCase):
    def test_takes_the_edited_tests_of_the_file_s_binaries_but_not_long_ones(self):
        tests = [("zago::zago", "edited"), ("zago::zago", "kept"), ("zago::zago", "m::edited"),
                 ("zago::zago", "not_edited"), ("zago::zago", "edited_too_long"), ("zustc::check", "edited"),
                 ("zustc::cranelift_backend", "cranelift_backend_matches_minclif::part_1")]
        long = ({"edited_too_long"}, order.long_tests(os.path.join(order.ROOT, ".config", "nextest.toml"))[1])
        fns = {"crates/zago/tests/zago.rs": {"edited", "edited_too_long"},
               "tests/cranelift_backend.rs": {"cranelift_backend_matches_minclif"}, "tests/common/par.rs": {"part"}}
        bins = {"crates/zago/tests/zago.rs": {"zago::zago"}, "tests/cranelift_backend.rs": {"zustc::cranelift_backend"}}
        got = order.choose(tests, set(), fns, bins, long, 4)
        self.assertEqual(sorted(got), [("zago::zago", "edited"), ("zago::zago", "m::edited")])

    def test_maps_files_to_the_binaries_of_their_tests(self):
        meta = {"packages": [
            {"name": "zustc", "manifest_path": os.path.join(order.ROOT, "Cargo.toml"), "targets": [
                {"kind": ["lib"], "name": "zustc", "src_path": os.path.join(order.ROOT, "src/lib.rs")},
                {"kind": ["bin"], "name": "zustc", "src_path": os.path.join(order.ROOT, "src/main.rs")},
                {"kind": ["test"], "name": "check", "src_path": os.path.join(order.ROOT, "tests/check.rs")}]},
            {"name": "zago", "manifest_path": os.path.join(order.ROOT, "crates/zago/Cargo.toml"), "targets": [
                {"kind": ["bin"], "name": "zago", "src_path": os.path.join(order.ROOT, "crates/zago/src/main.rs")},
                {"kind": ["test"], "name": "zago", "src_path": os.path.join(order.ROOT, "crates/zago/tests/zago.rs")}]}]}
        got = order.binaries_of(["src/lexer.rs", "tests/check.rs", "tests/common/par.rs", "crates/zago/src/lock.rs",
                                 "crates/zago/tests/zago.rs"], meta)
        self.assertEqual(got, {"src/lexer.rs": {"zustc", "zustc::bin/zustc"}, "tests/check.rs": {"zustc::check"},
                               "crates/zago/src/lock.rs": {"zago::bin/zago"},
                               "crates/zago/tests/zago.rs": {"zago::zago"}})


class First(unittest.TestCase):
    def test_chooses_last_failures_of_the_half_and_one_wave_of_long_ones(self):
        tests = "".join(f"zustc::cranelift_backend cranelift_backend_matches_minclif::part_{k}\n"
                        for k in range(1, 9))
        tests += "zustc::check short_one\nzustc::check passed_last_time\n"
        prev = tests.replace("zustc::check passed_last_time\n", "") + "zustc::check of_the_other_half\n"
        with tempfile.TemporaryDirectory() as d:
            a = argparse.Namespace(list=write(d, "list", tests), base="no-such-revision", prev=[write(d, "prev", prev)],
                                   threads=4, out=os.path.join(d, "filter"))
            quiet(order.first, a)
            got = read(a.out)
        self.assertEqual(got.count("binary_id("), 5)
        self.assertIn("(binary_id(=zustc::check) & test(=short_one))", got)
        self.assertIn("test(=cranelift_backend_matches_minclif::part_4))", got)
        self.assertNotIn("part_5", got)
        self.assertNotIn("passed_last_time", got)
        self.assertNotIn("of_the_other_half", got)

    def test_writes_no_filter_when_nothing_is_likely_to_fail(self):
        with tempfile.TemporaryDirectory() as d:
            a = argparse.Namespace(list=write(d, "list", "zustc::check one\n"), base="no-such-revision", prev=[],
                                   threads=4, out=write(d, "filter", "stale"))
            quiet(order.first, a)
            self.assertFalse(os.path.exists(a.out))


if __name__ == "__main__":
    unittest.main()
