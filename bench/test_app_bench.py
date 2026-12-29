"""Check the comparison's validation rules without compiling the applications."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import app_bench
import dioxus_bench


class AppBenchTest(unittest.TestCase):
    def test_close_ratios_do_not_round_to_a_tie(self):
        self.assertEqual(app_bench.speedup(2.1251), "2.13x")
        self.assertEqual(app_bench.speedup(0.9965), "0.9965x")
        self.assertEqual(app_bench.speedup(1.0001), "1.0001x")
        self.assertEqual(app_bench.speedup(1.000001), ">1x")
        self.assertEqual(app_bench.speedup(0.999999), "<1x")
        self.assertEqual(app_bench.speedup(1), "1x")

    def test_host_build_counts_two_versions_without_accepting_a_fallback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            stamp = root / "build" / "one" / "compiler"
            stamp.parent.mkdir(parents=True)
            stamp.write_text("zustc dev")
            worker = "  proc-macro worker helper built by zustc (shared host graph)\n"
            log = worker * 2
            counts = app_bench.check_host_build(root, log, 1, 2, 1)
            self.assertEqual(counts, {"proc_macros": 2, "build_scripts": 1})
            for bad in (worker, log.replace("by zustc", "by rustc", 1), log + "falling back to rustc"):
                with self.assertRaises(RuntimeError):
                    app_bench.check_host_build(root, bad, 1, 2, 1)
            stamp.write_text("rustc dev")
            with self.assertRaises(RuntimeError):
                app_bench.check_host_build(root, log, 1, 2, 1)

    def test_noop_rejects_compilation_after_the_separate_post_cold_build(self):
        def run(logs):
            with tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                results = [subprocess.CompletedProcess([], 0, b"", log) for log in logs]
                with patch("app_bench.subprocess.run", side_effect=results):
                    return app_bench.measure(work, SimpleNamespace(jobs=1), "cargo", {},
                                             lambda app, _: (app / "main.rs", {}, []),
                                             lambda *args: None, (), settle=True)

        row = run([b"", b"Compiling app", b"", b"", b""])
        self.assertTrue(row["post_cold_rebuilt"])
        self.assertEqual(len(row["noop_samples"]), 3)
        for bad in (b"Compiling app", b"1 fns compiled", b"worker foo built by zustc"):
            with self.assertRaisesRegex(RuntimeError, "unexpected rebuild"):
                run([b"", b"", b"", bad])

    def test_render_rejects_stale_initial_value_and_missing_listener(self):
        def verify(out):
            result = subprocess.CompletedProcess([], 0, out, b"")
            with patch("dioxus_bench.subprocess.run", return_value=result):
                dioxus_bench.probe(Path("."), Path("."), {}, "zago", "initial", {})

        text = b'CreateTextNode { value: "Value: 7" }'
        rendered = text + b', NewEventListener { name: "click" }'
        verify(rendered)
        for bad in (text, rendered.replace(b"7", b"0")):
            with self.assertRaisesRegex(RuntimeError, "unexpected output"):
                verify(bad)


if __name__ == "__main__":
    unittest.main()
