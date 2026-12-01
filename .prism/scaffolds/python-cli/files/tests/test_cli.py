"""End-to-end tests run the real entry point (`python3 -m {{project_snake}}`)."""

import subprocess
import sys
import unittest


def run_cli(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, "-m", "{{project_snake}}", *args],
        capture_output=True,
        text=True,
    )


class CliEndToEnd(unittest.TestCase):
    def test_version_command_prints_name_and_version(self):
        result = run_cli("version")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(result.stdout.startswith("{{project_slug}} "), result.stdout)

    def test_unknown_command_is_a_usage_error(self):
        result = run_cli("nope")
        self.assertEqual(result.returncode, 2)
        self.assertIn("invalid choice", result.stderr)


if __name__ == "__main__":
    unittest.main()
