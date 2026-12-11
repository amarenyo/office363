import importlib.util
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "version", Path(__file__).resolve().parents[1] / "version.py"
)
version_mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(version_mod)


class VersionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "Cargo.toml").write_text(
            '[package]\nname = "office363"\nversion = "1.2.3"\n', encoding="utf-8"
        )
        (self.root / "Cargo.lock").write_text(
            '[[package]]\nname = "dependency"\nversion = "9.0.0"\n\n'
            '[[package]]\nname = "office363"\nversion = "1.2.3"\n',
            encoding="utf-8",
        )

    def test_one_version_change_updates_cargo_toml_and_lock_only(self):
        self.assertEqual(version_mod.sync_version(self.root, version="2.10.4"), "2.10.4")
        self.assertEqual(
            version_mod.sync_version(self.root, check=True, tag="v2.10.4"), "2.10.4"
        )
        lock = (self.root / "Cargo.lock").read_text(encoding="utf-8")
        self.assertIn('name = "dependency"\nversion = "9.0.0"', lock)
        self.assertIn('name = "office363"\nversion = "2.10.4"', lock)

    def test_check_rejects_drift_without_mutating(self):
        lock_path = self.root / "Cargo.lock"
        lock_path.write_text(
            lock_path.read_text(encoding="utf-8").replace("1.2.3", "8.0.0"),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(ValueError, "Version mismatch"):
            version_mod.sync_version(self.root, check=True)
        self.assertIn("8.0.0", lock_path.read_text(encoding="utf-8"))
        version_mod.sync_version(self.root)
        self.assertEqual(version_mod.sync_version(self.root, check=True), "1.2.3")

    def test_invalid_versions_and_mismatched_tags_fail_before_mutation(self):
        for bad in ["v1.0.0", "01.0.0", "1.0", "1.0.0-beta.1", "1.0.0\n", "1.0.0;exit"]:
            with self.assertRaisesRegex(ValueError, "MAJOR.MINOR.PATCH"):
                version_mod.sync_version(self.root, version=bad)
        with self.assertRaisesRegex(ValueError, "does not match"):
            version_mod.sync_version(self.root, check=True, tag="v7.0.0")
        self.assertEqual(version_mod.sync_version(self.root, check=True), "1.2.3")


if __name__ == "__main__":
    unittest.main()
