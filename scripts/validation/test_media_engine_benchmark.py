import importlib.util
import pathlib
import unittest

path = pathlib.Path(__file__).with_name("media-engine-benchmark.py")
spec = importlib.util.spec_from_file_location("media_benchmark", path)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

class BenchmarkTests(unittest.TestCase):
    def test_summary_excludes_errors_without_hiding_them(self):
        out = mod.summarize([
            {"ok": True, "ms": 10.0}, {"ok": False, "ms": 999.0},
            {"ok": True, "ms": 20.0}, {"ok": True, "ms": 30.0}
        ])
        self.assertEqual(out, {"successes": 3, "failures": 1, "median_ms": 20.0, "p95_ms": 30.0})

    def test_no_success_has_no_latency_claim(self):
        self.assertEqual(mod.summarize([{"ok": False, "ms": 100}]),
                         {"successes": 0, "failures": 1, "median_ms": None, "p95_ms": None})

    def test_metadata_only_is_bounded_and_does_not_download(self):
        args = mod.search_args()
        self.assertIn("--skip-download", args)
        self.assertIn("--flat-playlist", args)
        self.assertIn("--ignore-config", args)
        self.assertTrue(args[-1].startswith("ytsearch10:"))

if __name__ == "__main__":
    unittest.main()
