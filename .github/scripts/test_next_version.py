import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from next_version import plan  # noqa: E402


class FirstReleaseTest(unittest.TestCase):
    def test_the_first_minor_merge_is_0_1_0(self):
        self.assertEqual(plan([], [], "dev", "minor", (0, 0, 0))["tag"], "v0.1.0-rc.1")

    def test_later_merges_add_candidates_until_main_promotes(self):
        tags = ["v0.1.0-rc.1"]
        self.assertEqual(plan(tags, [], "dev", "minor", (0, 0, 0))["tag"], "v0.1.0-rc.2")
        self.assertEqual(plan(tags, [], "main", "", (0, 0, 0))["tag"], "v0.1.0")

    def test_no_label_cuts_nothing(self):
        self.assertEqual(plan([], [], "dev", "", (0, 0, 0)), {"should_tag": "false"})


if __name__ == "__main__":
    unittest.main()
