"""Source parsing, tariff contracts, date boundaries and operator conflict tests."""

import datetime as dt
import sys
from pathlib import Path
import unittest
from copy import deepcopy

sys.path.append(str(Path(__file__).resolve().parents[3] / "scripts"))
from catalog import Hold
from vendor_sources import money, openai, anthropic, google_amount, grok, collect, deepseek
from vendor_prices import mapped, new_tariff, tracked, changes
from check_model_costs import table

DAY = dt.date(2026, 12, 18)
OAI = """Prices per 1M tokens.
up to 272,000 input tokens, including cached input. Above 272,000 input tokens
### Standard pricing data
| Model | Short context input | Short context output | Short context cached input | Short context 30m write | Short context 12h write | Long context input | Long context output | Long context cached input | Long context 30m write | Long context 12h write |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| gpt-9-test | $8 | $40 | $0.4 | $10 | $20 | $16 | $60 | $0.8 | $20 | $40 |

| Model | Input | Output | Cached input |
| --- | --- | --- | --- |
| gpt-8-test | $2 | $10 | $0.5 |

### Fast pricing data
| Model | Input | Output | Cached input |
| --- | --- | --- | --- |
| gpt-8-test | $4 | $20 | $1 |
"""
ANTH = """All prices are in USD
| Model | Base input tokens | 5m cache writes | 1h cache writes | Cache hits and refreshes | Output tokens |
| --- | --- | --- | --- | --- | --- |
| Claude Haiku 9.5 (for prompts up to 100,000 tokens) | $1 / MTok | $1.25 / MTok | $2 / MTok | $0.10 / MTok | $5 / MTok |
| Claude Haiku 9.5 (for prompts over 100,000 tokens) | $3 / MTok | $3.75 / MTok | $6 / MTok | $0.30 / MTok | $15 / MTok |
"""


def openai_spec():
    return collect({"openai": OAI}, DAY)["prices"]["gpt-9-test"]


class OfficialTest(unittest.TestCase):
    def test_openai(self):
        prices = dict(openai({"openai": OAI}, DAY))
        self.assertEqual(prices["gpt-8-test"]["tiers"][0][1]["output"], 10000000)
        t = table(new_tariff("gpt-9-test", openai_spec()))
        self.assertEqual(list(t), [0, 272001])
        self.assertEqual(t[0]["cache_write_12h"], 20)
        self.assertEqual(t[272001]["cache_write_12h"], 40)
        self.assertEqual(t[272001]["cache_write"], 20)

    def test_ambiguous_and_missing(self):
        for text in (
            OAI + OAI,
            OAI.replace("input | Short", "extra | Short", 1),
            OAI.replace("per 1M", "per 1K"),
            OAI.replace("$0.4", "$0.00000001"),
        ):
            self.assertFalse(collect({"openai": text}, DAY)["prices"])
        spec = openai_spec()
        del spec["tiers"][1][1]["cache_write_12h"]
        with self.assertRaises(Hold):
            new_tariff("gpt-9-test", spec)
        for bad in ("$NaN", "-", "¥5", "$0", "$2 per day", "€3", "1.00", "-$10", "$2.5e8"):
            with self.assertRaises(Hold):
                money(bad)

    def test_claude_cache_and_tiers(self):
        mid = "claude-haiku-9-5"
        vals = collect({"anthropic": ANTH}, DAY)
        self.assertIn("openai", vals["unavailable"])
        t = table(new_tariff(mid, vals["prices"][mid]))
        self.assertEqual(t[0]["cache_write_1h"], 2)
        self.assertEqual(t[100001]["cache_write_1h"], 6)
        self.assertNotIn(
            mid, collect({"anthropic": ANTH.replace("over 100,000", "over 120,000")}, DAY)["prices"]
        )

    def test_separate_storage_and_effective_date(self):
        text = "$0.075 through December 31, 2026. $0.15 starting January 1, 2027. $0.50 / 1,000,000 tokens per hour (storage price)"
        self.assertEqual(google_amount(text, dt.date(2026, 12, 31)), 75000)
        self.assertEqual(google_amount(text, dt.date(2027, 1, 1)), 150000)
        with self.assertRaises(Hold):
            google_amount(text.replace("January 1,", "January 5,"), DAY)
        self.assertEqual(google_amount("$0.25 (text / image / video) $0.50 (audio)", DAY), 250000)

    def test_strict_threshold(self):
        doc = """| Model | Context | Input / 1M tokens | Cached input / 1M tokens | Output / 1M tokens |
| --- | --- | --- | --- | --- |
| grok-8.7 (< 200k prompt tokens) | 500k | $2.00 | $0.50 | $6.00 |
| grok-8.7 (≥ 200k prompt tokens) | 500k | $4.00 | $1.00 | $12.00 |
"""
        self.assertEqual(dict(grok({"grok": doc}, DAY))["grok-8.7"]["tiers"][0][0], 199999)
        self.assertNotIn("grok-8.7", collect({"grok": doc.replace("≥", ">")}, DAY)["prices"])

    def test_source_change_and_idempotence(self):
        s = openai_spec()
        approved = new_tariff("gpt-9-test", s)
        new = deepcopy(s)
        new["tiers"][0][1]["input"] += 1000
        next_price = mapped("gpt-9-test", approved, new)
        self.assertNotEqual(approved, next_price)
        self.assertEqual(mapped("gpt-9-test", next_price, new), next_price)
        new["tiers"][0][1]["input"] *= 4
        with self.assertRaises(Hold):
            mapped("gpt-9-test", approved, new)

    def test_one_price_all_groups_and_manual_override(self):
        mid = "gpt-9-test"
        spec = openai_spec()
        old = new_tariff(mid, spec)
        ppm = {"alpha": 20000, "beta": 1000000}
        rules = [
            dict(
                group=k,
                speed="standard",
                rates=old["rates"],
                model=mid,
                group_multiplier_ppm=v,
                speed_multiplier_ppm=1000000,
                billing_mode="tiered_decimal",
                tiered=deepcopy(old["tiered"]),
            )
            for k, v in ppm.items()
        ]
        rt = dict(
            groups=[dict(name=k, enabled=True) for k in ppm],
            routes=[dict(group=k, model=mid, enabled=True, targets=[]) for k in ppm],
        )
        pair = [
            dict(pricing=dict(rules=rules), routing=rt),
            dict(official_prices=dict(models={mid: old}, group_multipliers_ppm=ppm), price_drafts={}),
        ]
        state = dict(vendor=tracked(pair))
        spec["tiers"][0][1]["output"] += 2000
        src = dict(prices={mid: spec}, unavailable=[])
        st = dict(held=[])
        items = changes(pair, state, {}, src, st)
        self.assertEqual([i["policy"]["multiplier_ppm"] for i in items], list(ppm.values()))
        rules[0]["tiered"]["source_digest"] = "changed"
        self.assertEqual(changes(pair, state, {}, src, st), [])
        self.assertEqual(st["held"][0][2], "operator_override")


class PublicationIntentTest(unittest.TestCase):
    def test_verification_preserves_original_digest(self):
        import tempfile
        import time
        from types import SimpleNamespace
        from unittest.mock import patch
        import sync

        spec = openai_spec()
        mid = "gpt-9-test"
        old = new_tariff(mid, spec)
        spec["tiers"][0][1]["input"] += 1000
        replacement = mapped(mid, old, spec)
        doc = dict(pricing=dict(version=1, rules=[]), routing=dict(version=1, routes=[]))
        before = [doc, dict(official_prices=dict(models={mid: old}))]
        after = deepcopy(before)
        after[0]["pricing"]["version"] = 2
        after[0]["routing"]["version"] = 2
        after[1]["official_prices"]["models"][mid] = replacement
        change = dict(
            model=mid, price=replacement, refresh=True, policy=dict(kind="vendor", group="demo")
        )
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            conf = base / "core.toml"
            conf.write_text('[model]\nconfig_file="' + str(conf) + '"\n')
            state = dict(format=1, policy=sync.digest([]), vendor={}, owned={})
            sync.save(base / "state.json", state)

            def check(site, old_pair, new_pair):
                intent = sync.read(base / "intent.json")
                self.assertEqual(intent["before_digest"], "original-document")
                self.assertEqual(intent["after_digest"], "new-document")

            args = SimpleNamespace(initialize=False, rollback=None, apply=True)
            with patch.object(sync, "verify_runtime", return_value="core"), patch.object(
                sync, "snapshot", return_value=dict(pair=before, digest="original-document")
            ), patch.object(sync, "discover", return_value=({}, [change])), patch.object(
                sync, "proposal", return_value={}
            ), patch.object(
                sync, "preflight", return_value=(dict(pair=after, digest="new-document"), "preview")
            ), patch.object(
                sync.vendor_prices, "download", return_value={"prices": {mid: spec}}
            ), patch.object(
                sync, "publish", side_effect=check
            ) as publish:
                sync.reconcile(
                    args,
                    dict(database="fixture", core_config=str(conf)),
                    dict(channel=[]),
                    base,
                    dict(started=int(time.time())),
                )
                publish.assert_called_once()
                self.assertFalse((base / "intent.json").exists())


class ChannelQuoteTest(unittest.TestCase):
    def test_vendor_ttl_with_channel_cost_ceiling(self):
        from sync import openai_channel_tariff

        official = {"prices": {"gpt-9-test": openai_spec()}}
        channel = new_tariff("gpt-9-test", openai_spec())
        for row in channel["tiered"]["tiers"]:
            row["rates"]["cache_write_12h"] = row["rates"]["cache_write"]
        actual = openai_channel_tariff("openai/gpt-9-test", official, channel, 1200000)
        self.assertEqual(table(actual)[0]["cache_write_12h"], 20)
        self.assertEqual(table(actual)[272001]["cache_write_12h"], 40)
        with self.assertRaises(Hold):
            openai_channel_tariff("openai/gpt-9-test", official, channel, 900000)
        with self.assertRaises(Hold):
            openai_channel_tariff("openai/gpt-8-test", official, channel, 1200000)
