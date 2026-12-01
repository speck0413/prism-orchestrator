"""Tests use the public API only."""

import unittest

import {{project_snake}}


class PublicApi(unittest.TestCase):
    def test_exposes_a_version(self):
        self.assertTrue({{project_snake}}.__version__)

    def test_all_names_exist(self):
        for name in {{project_snake}}.__all__:
            self.assertTrue(hasattr({{project_snake}}, name), name)


if __name__ == "__main__":
    unittest.main()
