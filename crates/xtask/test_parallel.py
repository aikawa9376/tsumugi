import json
import unittest

from parallel import programs, summarize


class ParallelTests(unittest.TestCase):
    def test_selects_only_test_executables_and_starts_slow_targets_first(self):
        def artifact(name, test=True, executable=True):
            return json.dumps({
                "reason": "compiler-artifact",
                "manifest_path": "C:\\some dir\\Cargo.toml",
                "target": {"name": name, "kind": ["lib"]},
                "profile": {"test": test},
                "executable": name if executable else None,
            })

        lines = [
            artifact("other"), artifact("tsumugi_host"), artifact("headless"),
            artifact("bin", test=False), artifact("dep", executable=False),
            '{"reason":"build-finished","success":true}',
        ]
        lines.append(json.dumps({
            "reason": "build-script-executed", "package_id": "one",
            "linked_paths": ["native=target/debug/build/lib", "outside"],
            "out_dir": "target/debug/build/out",
        }))
        selected, paths, outputs = programs(lines)
        self.assertEqual(paths, ["target/debug/build/lib", "outside"])
        self.assertEqual(outputs, {"one": "target/debug/build/out"})
        self.assertEqual([p["executable"] for p in selected],
                         ["headless", "tsumugi_host", "other"])
        self.assertEqual(selected[0]["manifest_path"], "C:\\some dir\\Cargo.toml")

    def test_counts_tests_and_keeps_failures_without_a_result_line(self):
        totals, failures = summarize([
            ("one", 0, "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out"),
            ("two", 101, "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out"),
            ("crash", -9, ""),
        ])
        self.assertEqual(totals, (5, 1, 1))
        self.assertEqual(failures, ["two", "crash"])
