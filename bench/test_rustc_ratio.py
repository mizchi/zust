"""Exercise the gen1000 measurement protocol without running a compiler."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import rustc_ratio


class Gen1000Test(unittest.TestCase):
    def test_cold_samples_remove_sidecars_and_warm_samples_reuse_them(self):
        calls = {"zustc": 0, "rustc": 0}
        reps = 3

        def timed(command):
            exe = Path(command[command.index("-o") + 1])
            store = exe.parent
            name = store.name
            n = calls[name]
            calls[name] += 1
            sidecar = store / "p.future-cache"
            nested = store / "r-incr" / "part"
            if n < reps:
                self.assertEqual(list(store.iterdir()), [])
            else:
                self.assertTrue(sidecar.is_file())
                self.assertTrue(nested.is_file())
            exe.write_bytes(b"executable" * 10)
            sidecar.write_bytes(b"123")
            nested.parent.mkdir(exist_ok=True)
            nested.write_bytes(b"45678")
            return n, 1234

        with tempfile.TemporaryDirectory() as root, patch.object(rustc_ratio, "W", root), \
                patch.object(rustc_ratio, "timed", timed):
            results = rustc_ratio.gen1000(reps)
        for compiler, count in calls.items():
            self.assertEqual(count, 3 * reps)
            self.assertEqual(results[compiler], {
                "cold": 1, "no-op": 4, "edit": 7, "peak RSS": 1234, "disk": 8,
            })


if __name__ == "__main__":
    unittest.main()
