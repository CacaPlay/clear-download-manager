import importlib.util
import pathlib
import unittest

path = pathlib.Path(__file__).with_name("media-search-benchmark.py")
spec = importlib.util.spec_from_file_location("search_bench", path)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

class SearchBenchmarkTests(unittest.TestCase):
    def test_stable_ids_deduplicate_without_reordering(self):
        rows = [{"id":"b"},{"id":"a"},{"id":"b"},{"title":"missing"},{"id":"c"}]
        self.assertEqual(mod.unique_ids(rows), ["b","a","c"])

    def test_exact_baseline_and_stream_flags(self):
        self.assertEqual(mod.search_args(10,0,False)[-1], "ytsearch10:" + mod.QUERY)
        self.assertEqual(mod.search_args(10,10,False)[-1], "ytsearch20:" + mod.QUERY)
        self.assertIn("--dump-single-json", mod.search_args(20,0,False))
        self.assertIn("--lazy-playlist", mod.search_args(20,0,True))
        for args in (mod.search_args(10,0,False), mod.search_args(20,0,True)):
            self.assertIn("--skip-download",args)

    def test_partial_results_are_not_complete_success(self):
        got = mod.summarize_trials([{"ok":False,"count":12,"firstMs":50,"tenMs":100,"totalMs":200},
                                    {"ok":True,"count":20,"firstMs":100,"tenMs":150,"totalMs":300}])
        self.assertEqual(got["completeCount"],1)
        self.assertEqual(got["counts"],[12,20])
        self.assertEqual(got["total"]["median_ms"],300)

if __name__ == "__main__":
    unittest.main()
