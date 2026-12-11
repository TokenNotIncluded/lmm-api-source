#!/usr/bin/env python3
"""Exercise environment selection and source-pinned deployment inventory."""
import configparser
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("deployment_plan", ROOT / "scripts/deployment-plan.py")
deploy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(deploy)
spec = importlib.util.spec_from_file_location("distribution", ROOT / "scripts/build-distribution.py")
distribution = importlib.util.module_from_spec(spec)
spec.loader.exec_module(distribution)


def target(name):
    return {"name": name, "host": name + ".example.test", "root": "/srv/application-shadow",
            "components": {"web": {"health_url": "http://127.0.0.1:18090/sign-in"}}}


class DeploymentPlanTests(unittest.TestCase):
    def test_extensions_socket_keeps_the_configured_listener_during_restart(self):
        unit = configparser.ConfigParser(interpolation=None)
        unit.read_string((ROOT / "deployment/native/templates/lmm-extensions.socket").read_text())
        host = tomllib.loads((ROOT / "config/extensions.example.toml").read_text())["host"]
        listener = unit["Socket"]
        self.assertEqual(listener["ListenStream"], host["listen"])
        self.assertEqual(listener["FileDescriptorName"], "lmm-extensions-http")
        self.assertFalse(listener.getboolean("Accept", fallback=True))
        self.assertFalse(listener.getboolean("FlushPending", fallback=True))
        self.assertEqual(unit["Install"]["WantedBy"], "sockets.target")

    def test_inventory_is_not_limited_to_a_pair_of_servers(self):
        targets = [target("node" + str(i)) for i in range(9)]
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {
            "DEPLOY_TARGETS": json.dumps(targets), "GITHUB_OUTPUT": str(Path(temp) / "output"),
            "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": "shadow-v1.2.3",
            "DEPLOY_VERSION": "", "SELECT_TARGETS": "all", "SELECT_COMPONENTS": "all",
        }):
            self.assertEqual(len(deploy.selected_targets()), 9)
            deploy.plan()
            output = (Path(temp) / "output").read_text()
            self.assertIn("version=1.2.3\n", output)
            matrix = json.loads(output.split("matrix=", 1)[1].splitlines()[0])
            self.assertEqual([x["component"] for x in matrix["include"]], ["web"])

    def test_automatic_web_scope_uses_only_a_proven_base_and_all_targets(self):
        base, revision = "a" * 40, "b" * 40
        with patch.dict(os.environ, {"SELECT_TARGETS": "all", "SELECT_COMPONENTS": "all",
                                     "DEPLOY_BASE_REVISION": base, "DEPLOY_REVISION": revision,
                                     "DEPLOY_WEB_BASE": ""}), patch.object(deploy.subprocess, "run") as proof:
            proof.return_value.returncode = 0
            self.assertEqual(deploy.selection(), ("web", base))
            self.assertEqual(proof.call_args.args[0][-4:], ["--base", base, "--revision", revision])
            proof.return_value.returncode = 1
            self.assertEqual(deploy.selection(), ("all", ""))
            proof.reset_mock()
            with patch.dict(os.environ, {"SELECT_TARGETS": "origin"}):
                self.assertEqual(deploy.selection(), ("all", ""))
                proof.assert_not_called()

    def test_unknown_selection_and_duplicate_names_fail_before_any_ssh(self):
        with patch.dict(os.environ, {"DEPLOY_TARGETS": json.dumps([target("node")]),
                                    "SELECT_TARGETS": "missing", "SELECT_COMPONENTS": "all"}):
            with self.assertRaisesRegex(ValueError, "does not exist"):
                deploy.selected_targets()
        with patch.dict(os.environ, {"DEPLOY_TARGETS": json.dumps([target("node"), target("node")]),
                                    "SELECT_TARGETS": "all", "SELECT_COMPONENTS": "all"}):
            with self.assertRaisesRegex(ValueError, "unique"):
                deploy.selected_targets()

    def test_string_false_cannot_enable_rollback_by_coercion(self):
        configured = {**target("node"), "allow_rollback": "false"}
        with patch.dict(os.environ, {"DEPLOY_TARGETS": json.dumps([configured]),
                                    "SELECT_TARGETS": "all", "SELECT_COMPONENTS": "all"}):
            with self.assertRaisesRegex(ValueError, "JSON boolean"):
                deploy.selected_targets()

    def test_web_only_inventory_keeps_backend_checks_without_backend_archives(self):
        revision, base = "a" * 40, "b" * 40
        origin, edge = target("origin"), target("edge")
        origin["components"]["core"] = {
            "health_url": "http://127.0.0.1:3101/health/ready",
            "service": "lmm-core", "config": "/etc/lmm/core.toml", "user": "lmm-core",
        }
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {
            "DEPLOY_TARGETS": json.dumps([origin, edge]), "SELECT_TARGETS": "all",
            "SELECT_COMPONENTS": "web", "DEPLOY_REVISION": revision, "DEPLOY_WEB_BASE": base,
        }):
            work = Path(temp)
            (work / "web").mkdir()
            (work / "web/index.html").write_text("<!doctype html>Web update")
            distribution.build(ROOT, "web", "1.2.3", revision, "any", work / "web", work / "artifacts")
            deploy.inventory(work / "artifacts", work / "inventory.json")
            hosts = json.loads((work / "inventory.json").read_text())["all"]["hosts"]
            self.assertEqual(hosts["origin"]["deploy_web_base"], base)
            self.assertEqual([c["name"] for c in hosts["origin"]["deploy_components"]], ["web"])
            self.assertEqual([c["name"] for c in hosts["origin"]["deploy_web_backends"]], ["core"])
            self.assertEqual(hosts["edge"]["deploy_web_backends"], [])
            os.environ["SELECT_TARGETS"] = "edge"
            with self.assertRaisesRegex(ValueError, "all configured targets"):
                deploy.inventory(work / "artifacts", work / "wrong.json")

    def test_real_archive_is_checked_before_inventory_is_emitted(self):
        revision = "a" * 40
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            (work / "web").mkdir()
            (work / "web/index.html").write_text("<!doctype html>new build")
            archive = distribution.build(ROOT, "web", "1.2.3", revision, "any", work / "web", work / "artifacts")
            with patch.dict(os.environ, {"DEPLOY_TARGETS": json.dumps([target("node")]),
                                        "SELECT_TARGETS": "all", "SELECT_COMPONENTS": "web",
                                        "DEPLOY_REVISION": revision}):
                deploy.inventory(work / "artifacts", work / "inventory.json")
                host = json.loads((work / "inventory.json").read_text())["all"]["hosts"]["node"]
                self.assertEqual(host["deploy_components"][0]["archive"], str(archive))
                self.assertGreater(host["deploy_components"][0]["expanded_bytes"], 0)
                self.assertIs(host["deploy_allow_rollback"], True)
                os.environ["DEPLOY_REVISION"] = "b" * 40
                with self.assertRaises(ValueError):
                    deploy.inventory(work / "artifacts", work / "wrong.json")
                self.assertFalse((work / "wrong.json").exists())


if __name__ == "__main__":
    unittest.main()
