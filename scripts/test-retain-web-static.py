#!/usr/bin/env python3
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "static_retention", Path(__file__).with_name("retain-web-static.py")
)
retention = importlib.util.module_from_spec(spec)
spec.loader.exec_module(retention)


class RetainStatic(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.fallback = self.root / "static-retained"
        self.static = self.fallback / "static"
        (self.static / "js").mkdir(parents=True)

    def release(self, revision, name, body):
        slot = self.root / revision[0]
        source = slot / "dist/static" / name
        source.parent.mkdir(parents=True)
        source.write_bytes(body)
        manifest = {"component": "web", "revision": revision,
                    "files": {"dist/static/" + name: {"sha256": hashlib.sha256(body).hexdigest()}}}
        (slot / "MANIFEST.json").write_text(json.dumps(manifest))
        return slot, source

    def add_ssmcp(self, slot, name, body):
        source = slot / "dist/ssmcp-assets/static" / name
        source.parent.mkdir(parents=True, exist_ok=True)
        source.write_bytes(body)
        manifest = json.loads((slot / "MANIFEST.json").read_text())
        manifest["files"]["dist/ssmcp-assets/static/" + name] = {
            "sha256": hashlib.sha256(body).hexdigest()}
        (slot / "MANIFEST.json").write_text(json.dumps(manifest))
        return source

    def test_keeps_one_managed_generation_and_preserves_existing_fallback(self):
        legacy = self.static / "js/legacy.abcdef12.js"
        legacy.write_bytes(b"pre-existing fallback")
        first, original = self.release("a" * 40, "js/chunk.abcdef12.js", b"first")
        old = self.static / "js/chunk.abcdef12.js"
        self.assertEqual(retention.retain(first, self.fallback, check_only=True)["would_add"], 1)
        self.assertFalse(old.exists())
        self.assertEqual(retention.retain(first, self.fallback)["added"], 1)
        self.assertEqual(original.stat().st_ino, old.stat().st_ino)
        original.unlink()
        self.assertEqual(old.read_bytes(), b"first")
        second, _ = self.release("b" * 40, "js/chunk.fedcba91.js.LICENSE.txt", b"second")
        self.assertEqual(retention.retain(second, self.fallback)["removed"], 1)
        self.assertFalse(old.exists())
        self.assertEqual(legacy.read_bytes(), b"pre-existing fallback")
        self.assertEqual(retention.retain(second, self.fallback)["added"], 0)

    def test_refuses_conflicting_content_before_modifying_fallback(self):
        name = "js/chunk.abcdef12.js"
        slot, _ = self.release("a" * 40, name, b"source")
        (self.static / name).write_bytes(b"conflict")
        with self.assertRaisesRegex(ValueError, "collision"):
            retention.retain(slot, self.fallback)
        self.assertEqual((self.static / name).read_bytes(), b"conflict")
        self.assertFalse((self.fallback / "ci-web-retained.json").exists())

    def test_replays_recorded_ownership_after_an_interrupted_link(self):
        name = "js/chunk.abcdef12.js"
        slot, _ = self.release("a" * 40, name, b"source")
        retention.write_receipt(self.fallback / "ci-web-retained.json",
                                {name: hashlib.sha256(b"source").hexdigest()})
        result = retention.retain(slot, self.fallback)
        self.assertEqual((result["added"], result["managed"]), (1, 1))

    def test_rejects_a_fallback_subdirectory_that_redirects_links(self):
        slot, _ = self.release("a" * 40, "js/chunk.abcdef12.js", b"source")
        elsewhere = self.root / "outside"
        elsewhere.mkdir()
        (self.static / "js").rmdir()
        (self.static / "js").symlink_to(elsewhere, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symbolic link"):
            retention.retain(slot, self.fallback)
        self.assertEqual(list(elsewhere.iterdir()), [])

    def test_keeps_and_prunes_one_generation_in_each_edition_namespace(self):
        name = "js/page.abcdef12.js"
        first, full_source = self.release("a" * 40, name, b"full first")
        ssmcp_source = self.add_ssmcp(first, name, b"ssmcp first")
        release_files = {str(path.relative_to(first)): path.read_bytes()
                         for path in first.rglob("*") if path.is_file()}
        ssmcp_root = self.fallback / "ssmcp-assets/static"
        self.assertEqual(retention.retain(first, self.fallback, check_only=True)["would_add"], 2)
        self.assertFalse(ssmcp_root.exists())
        result = retention.retain(first, self.fallback)
        self.assertEqual((result["added"], result["managed"]), (2, 2))
        self.assertEqual({str(path.relative_to(first)): path.read_bytes()
                          for path in first.rglob("*") if path.is_file()}, release_files)
        self.assertEqual(full_source.stat().st_ino, (self.static / name).stat().st_ino)
        self.assertEqual(ssmcp_source.stat().st_ino, (ssmcp_root / name).stat().st_ino)
        full_source.unlink()
        ssmcp_source.unlink()
        self.assertEqual((self.static / name).read_bytes(), b"full first")
        self.assertEqual((ssmcp_root / name).read_bytes(), b"ssmcp first")
        unmanaged = ssmcp_root / "js/manual.abcdfed1.js"
        unmanaged.write_bytes(b"separately provisioned")

        next_name = "js/page.fedcba91.js.LICENSE.txt"
        second, _ = self.release("b" * 40, next_name, b"full next")
        self.add_ssmcp(second, next_name, b"ssmcp next")
        result = retention.retain(second, self.fallback)
        self.assertEqual((result["added"], result["removed"], result["managed"]), (2, 2, 2))
        self.assertFalse((self.static / name).exists())
        self.assertFalse((ssmcp_root / name).exists())
        self.assertEqual((self.static / next_name).read_bytes(), b"full next")
        self.assertEqual((ssmcp_root / next_name).read_bytes(), b"ssmcp next")
        self.assertEqual(unmanaged.read_bytes(), b"separately provisioned")
        self.assertEqual(retention.retain(second, self.fallback)["added"], 0)

    def test_ssmcp_conflict_or_bad_manifest_cannot_mutate_either_namespace(self):
        old_name = "js/page.abcdef12.js"
        first, _ = self.release("a" * 40, old_name, b"full first")
        self.add_ssmcp(first, old_name, b"ssmcp first")
        retention.retain(first, self.fallback)
        name = "js/page.fedcba91.js"
        second, _ = self.release("b" * 40, name, b"full next")
        source = self.add_ssmcp(second, name, b"ssmcp next")
        collision = self.fallback / "ssmcp-assets/static" / name
        collision.write_bytes(b"conflicting retained bytes")

        def snapshot():
            return {str(path.relative_to(self.fallback)): path.read_bytes()
                    for path in self.fallback.rglob("*") if path.is_file()}

        before = snapshot()
        with self.assertRaisesRegex(ValueError, "collision"):
            retention.retain(second, self.fallback)
        self.assertEqual(snapshot(), before)
        collision.unlink()
        source.write_bytes(b"changed after manifest verification")
        before = snapshot()
        with self.assertRaisesRegex(ValueError, "differs from its manifest"):
            retention.retain(second, self.fallback)
        self.assertEqual(snapshot(), before)

    def test_rejects_a_redirected_ssmcp_namespace_before_global_changes(self):
        slot, _ = self.release("a" * 40, "js/page.abcdef12.js", b"full")
        self.add_ssmcp(slot, "js/page.abcdef12.js", b"ssmcp")
        elsewhere = self.root / "outside"
        elsewhere.mkdir()
        (self.fallback / "ssmcp-assets").symlink_to(elsewhere, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symbolic link"):
            retention.retain(slot, self.fallback)
        self.assertEqual(list(self.static.rglob("*.js")), [])
        self.assertEqual(list(elsewhere.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
