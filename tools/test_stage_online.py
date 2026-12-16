"""Offline synthetic import checks. No production server or live files."""
import json
from pathlib import Path
import tempfile
import unittest

from stage_online import convert, stage_stores


class Stage(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.resources = root / "resources"
        self.backup = root / "backup"
        self.store = self.resources / "online/store.json"
        self.data = {
            "jobs": {"wallet:a": 125, "points": [{"name": "stop"}]},
            "garage": {"cars:a": [{"name": "x", "paid": 10, "model": "y",
                                   "looks": {"paint": 42}}], "dealers": []},
            "progress": {"p:a": {"xp": 1234, "day": 1, "counts": [None, 3],
                                  "done": {"3": True}, "streak": 5},
                         "p:b": {"xp": 215}, "top": {"a": {"name": "First", "xp": 1}}},
        }
        for name, fields in self.data.items():
            folder = self.resources / name
            folder.mkdir(parents=True)
            (folder / "store.json").write_text(json.dumps(fields))

    def test_copy_union_and_no_clobber(self):
        self.assertEqual(stage_stores(self.resources, self.backup), 2)
        before = self.store.read_bytes()
        data = json.loads(before)
        first = data["legacy:1"]
        self.assertEqual((first["owner"], first["nick"], first["cash"], first["xp"]),
                         ("a", "First", 125, 1234))
        self.assertEqual(first["daily"]["counts"], {"2": 3})
        self.assertEqual(first["daily"]["done"], {"3": True})
        self.assertEqual(first["daily"]["streak"], 5)
        self.assertEqual(first["cars"][0]["looks"]["paint"], 42)
        self.assertEqual(data["legacy:2"]["cash"], 0)
        self.assertEqual(data["dealers"], [])
        self.assertEqual(data["points"], self.data["jobs"]["points"])
        for name, fields in self.data.items():
            raw = (self.resources / name / "store.json").read_bytes()
            self.assertEqual(raw, (self.backup / (name + ".json")).read_bytes())
            self.assertEqual(json.loads(raw), fields)
        with self.assertRaises(ValueError):
            stage_stores(self.resources, self.backup)
        self.assertEqual(before, self.store.read_bytes())

    def test_empty_and_missing(self):
        for name in self.data:
            (self.resources / name / "store.json").unlink()
        with self.assertRaises(ValueError):
            stage_stores(self.resources, self.backup)
        self.assertFalse(self.store.exists())
        self.assertEqual(stage_stores(self.resources, self.backup, list(self.data)), 0)

    def test_malformed_or_oversize(self):
        for n in [True, 1.5, -1, 2**53]:
            with self.assertRaises(ValueError):
                convert({**self.data, "jobs": {"wallet:x": n}})
        with self.assertRaises(ValueError):
            convert({**self.data, "jobs": {"points": ["x" * 4_000_000]}})


if __name__ == "__main__":
    unittest.main()
