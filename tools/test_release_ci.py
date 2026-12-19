import unittest
from release_ci import next_release


class ReleasePlan(unittest.TestCase):
    def test_first_release_skips_imported_tags(self):
        self.assertEqual(next_release(None, ['p11.201', 'p11.9', 'p11.rc']), ('p11.202', 0))

    def test_latest_published_build_is_preserved(self):
        last = {'tagName': 'p11.202', 'name': 'p11.202 (build 197)'}
        self.assertEqual(next_release(last, []), ('p11.203', 197))
