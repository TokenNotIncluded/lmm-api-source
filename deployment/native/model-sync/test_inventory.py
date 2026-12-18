"""Offline checks for reference prices. No upstream access or database needed."""

from copy import deepcopy
import unittest
import sys
from pathlib import Path

sys.path.append(str(Path(__file__).resolve().parents[3] / "scripts"))
from preflight import bootstrap_catalog
from catalog import Hold, proposal, record_success
from inventory import catalog, claude, index, router


def row(mid="vendor/a", prompt="0.000002", completion="0.000005", **extra):
    return dict(
        id=mid,
        pricing=dict(prompt=prompt, completion=completion, **extra),
        architecture={"output_modalities": ["text"]},
    )


class Inventory(unittest.TestCase):
    def test_no_route_no_overwrite(self):
        ids = ["vendor/" + c for c in "abcdef"]
        quotes = index([row(i) for i in ids])
        d = dict(
            routing=dict(
                version=2, routes=[dict(id=1, targets=[dict(id=1)], model=ids[0], enabled=False)]
            ),
            pricing=dict(version=8, rules=[dict(model=ids[1])]),
        )
        b = dict(
            discoveries={"10": {"models": ids}},
            official_prices=dict(models={ids[2]: {"manual": True}}, follows={ids[3]: ids[4]}),
        )
        cfg = dict(channel=[dict(id=10, group="G", kind="paid")])
        state = {}

        def plan():
            return catalog((d, b), cfg, state, {}, quotes, {"held": []})[0]

        items = plan()
        self.assertEqual([i["model"] for i in items], [ids[5]])
        req = proposal((d, b), items, {}, 1)
        self.assertEqual(req["routing"]["routes"], d["routing"]["routes"])
        self.assertEqual(req["prices"]["rules"], d["pricing"]["rules"])
        record_success(state, (d, b), (d, req["bindings"]), items)
        b = req["bindings"]
        self.assertEqual(plan(), [])
        quotes[ids[5]]["pricing"]["prompt"] = "0.000003"
        self.assertEqual(len(plan()), 1)
        b["official_prices"]["models"][ids[5]]["source_unit"] = "manual"
        self.assertEqual(plan(), [])

    def test_paused_upstream_only_affects_disposable_bootstrap(self):
        stopped = dict(upstream_id=1, enabled=True, weight=100)
        active = dict(upstream_id=2, enabled=True, weight=100)
        doc = dict(
            routing=dict(
                version=5,
                upstreams=[dict(id=1, enabled=False), dict(id=2, enabled=True)],
                routes=[
                    dict(enabled=True, targets=[stopped]),
                    dict(enabled=True, targets=[stopped.copy(), active]),
                ],
            ),
            pricing=dict(version=3),
        )
        original = deepcopy(doc)
        routing, prices = bootstrap_catalog(doc)
        self.assertEqual(doc, original)
        self.assertEqual((routing["version"], prices["version"]), (4, 2))
        self.assertFalse(routing["routes"][0]["enabled"])
        self.assertTrue(routing["routes"][1]["enabled"])
        self.assertFalse(routing["routes"][1]["targets"][0]["enabled"])
        self.assertEqual(routing["routes"][1]["targets"][1], active)
        doc["pricing"]["version"] = 1
        with self.assertRaises(Hold):
            bootstrap_catalog(doc)
        doc["routing"]["upstreams"][0]["enabled"] = True
        self.assertEqual(bootstrap_catalog(doc), (doc["routing"], doc["pricing"]))

    def test_routed_sentinel(self):
        for mid in ["openrouter/auto-code", "vendor/unknown"]:
            q = row(mid, "-1", "-1")
            with self.assertRaises(Hold):
                router(mid, q)
            if mid == "openrouter/auto-code":
                self.assertEqual(router(mid, q, True)["billing_mode"], "upstream_cost")
            else:
                with self.assertRaises(Hold):
                    router(mid, q, True)

    def test_invalid_price(self):
        for q in (
            row(prompt="-1"),
            row(prompt="1e98"),
            row(prompt="0"),
            row(request="0.01"),
            row(other="1"),
            row("v/m:free", "0", "0", audio="1"),
            row("v/m:free"),
        ):
            with self.subTest(q=q), self.assertRaises(Hold):
                router(q["id"], q)
        with self.assertRaises(Hold):
            index([row(), row()])
        q = row("v/m:free", "0", "0")
        self.assertEqual(router(q["id"], q)["tiered"]["tiers"][0]["rates"]["input"]["numerator"], 0)

    def test_schedule_and_context(self):
        q = row(
            overrides=[
                dict(utc_days=[1], prompt="0.000005"),
                dict(utc_days=[6], completion="0.000001"),
            ]
        )
        copy = deepcopy(q)
        price = router(q["id"], q)
        self.assertEqual(q, copy)
        rates = price["tiered"]["tiers"][0]["rates"]
        self.assertEqual((rates["input"]["numerator"], rates["output"]["numerator"]), (5, 5))
        self.assertIn("maximum", price["source_unit"])
        q = row(overrides=[dict(min_prompt_tokens=8000, prompt="0.000003")])
        tiers = router(q["id"], q)["tiered"]["tiers"]
        self.assertEqual([r["up_to_input_tokens"] for r in tiers], [8000, None])
        self.assertEqual(tiers[1]["rates"]["input"]["numerator"], 3)

    def test_archived_sku(self):
        price = claude("claude-3-5-haiku-20241022", {})
        self.assertIn("archived", price["source_unit"])
        with self.assertRaises(Hold):
            claude("claude-3-5-haiku-20241023", {})
