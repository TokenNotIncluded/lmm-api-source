"""Independent receipt replays and channel-specific price floor checks."""
import copy
import json
from pathlib import Path
import runpy
import unittest

from check_model_costs import audit, compare
from replay_model_receipts import recompute, replay


ROOT = Path(__file__).resolve().parents[1]
CATALOG = runpy.run_path(str(ROOT / "scripts/model-price-catalog.py"))
MODELS = CATALOG["load_catalog"](ROOT / "config/model-prices/index.toml")
ASTRA = MODELS["gpt-6.3-astra"]
FLASH = MODELS["deepseek/deepseek-v4.1-flash"]


def quote():
    return {"model": "gpt-6.3-astra", "group": "example", "version": 2, "tiered": {
        "tariff": copy.deepcopy(ASTRA["tiered"]), "input_semantics": "inclusive",
        "group_multiplier_ppm": 1_000_000, "speed_multiplier_ppm": 1_000_000,
        "credits_per_usd": 500_000,
    }}


class Receipts(unittest.TestCase):
    def test_long_context_uses_whole_prompt_including_cache(self):
        q = quote()
        usage = dict(input=272000, cached=10000, output=100)
        self.assertEqual(recompute(q, usage), 1052000)
        usage["input"] += 1
        self.assertEqual(recompute(q, usage), 2103008)

    def test_twelve_hour_partition_and_multipliers(self):
        q = quote()
        q["tiered"].update(group_multiplier_ppm=20000, speed_multiplier_ppm=2000000)
        usage = dict(input=200, cached=100, output=10, cache_creation=dict(total=50, twelve_hour=30))
        # 50*8 + 100*0.4 + 20*10 + 30*20 + 10*40, final rounding only.
        self.assertEqual(recompute(q, usage), 33)
        del usage["cache_creation"]["twelve_hour"]
        with self.assertRaises(ValueError):
            recompute(q, usage)
        q["tiered"]["discount"] = {"numerator": 1, "denominator": 2}
        with self.assertRaises(ValueError):
            recompute(q, dict(input=1, cached=0, output=0))

    def test_positive_minimum_and_free(self):
        q = quote()
        usage = dict(input=1, cached=1, output=0)
        self.assertEqual(recompute(q, usage), 1)
        q["tiered"]["group_multiplier_ppm"] = 0
        self.assertEqual(recompute(q, usage), 0)
        with self.assertRaises(ValueError):
            recompute(q, dict(input=1, cached=2, output=0))

    def test_anthropic_remainder_and_split(self):
        q = quote()
        p = q["tiered"]
        p.update(input_semantics="anthropic_text", cache_creation_mode="generic_remainder_v1")
        t = p["tariff"]
        t.update(revision=3, uses_cache_write_1h=True, uses_cache_write_12h=False)
        for row in t["tiers"]:
            rates = row["rates"]
            rates["cache_write_1h"] = rates.pop("cache_write_12h")
        usage = dict(input=100, cached=0, output=0, cache_creation=dict(
            total=100, five_minute=20, one_hour=40, reported_total=100,
            cache_creation_mode="generic_remainder_v1"))
        self.assertEqual(recompute(q, usage), 700)
        t["revision"] = 2
        del p["cache_creation_mode"]
        usage["cache_creation"] = dict(total=100, five_minute=60)
        self.assertEqual(recompute(q, usage), 700)
        usage["cache_creation"]["one_hour"] = 41
        with self.assertRaises(ValueError):
            recompute(q, usage)

    def test_conflict_unsupported_and_offsetting_mismatches_stay_visible(self):
        q = quote()
        row = [q, dict(input=1, cached=0, output=0), 4, 1, 0, 0, 1]
        rows = [row, row[:-1] + [2], [dict(q, image={})] + row[1:],
                row[:2] + [3] + row[3:], row[:2] + [5] + row[3:]]
        summary = replay(map(json.dumps, rows))
        self.assertEqual(summary["receipt_conflicts"], 1)
        self.assertEqual(summary["unsupported"], 1)
        self.assertEqual(summary["mismatches"], 2)
        self.assertEqual(summary["absolute_delta"], 2)
        self.assertEqual(summary["charged_credits"], summary["expected_credits"])


class Costs(unittest.TestCase):
    def test_multiplier_and_net_proceeds(self):
        rule = dict(FLASH, group_multiplier_ppm=1200000, speed_multiplier_ppm=1000000)
        self.assertEqual(compare(rule, FLASH)["min_net_to_cost"], "6/5")
        self.assertEqual(compare(rule, FLASH, 800000)["min_net_to_cost"], "24/25")
        self.assertEqual(compare(rule, FLASH, 800000)["status"], "below_cost")
        self.assertEqual(compare(rule, FLASH, cost_ppm=1210000)["status"], "below_cost")

    def test_misaligned_context_threshold_checks_intermediate_range(self):
        rule = dict(copy.deepcopy(ASTRA), group_multiplier_ppm=1200000, speed_multiplier_ppm=1000000)
        rule["tiered"]["tiers"][0]["up_to_input_tokens"] = 272001
        result = compare(rule, ASTRA)
        self.assertEqual(result["status"], "below_cost")
        self.assertIn("cache_write_12h", result["below"])

    def test_target_model_identity_and_unknown_cost(self):
        rule = dict(FLASH, model="local", group="retail", speed="standard",
                    group_multiplier_ppm=1200000, speed_multiplier_ppm=1000000)
        target = dict(upstream_id=5, upstream_model="exact", enabled=True, speeds=["standard"])
        route = dict(enabled=True, model="local", group="retail", speeds=["standard"],
                     targets=[target, dict(target, upstream_model="other"),
                              dict(target, upstream_id=6)])
        config = {"routing": {"routes": [route], "groups": [dict(name="retail", enabled=True)],
                              "upstreams": [dict(id=5, enabled=True)]},
                  "prices": {"rules": [rule]}}
        report = audit(config, {"local": ASTRA, "exact": FLASH}, 5)
        self.assertEqual([x["status"] for x in report], ["covered_text_rates", "missing_cost"])
        config["prices"]["rules"] = []
        self.assertEqual(audit(config, {}, 5)[0]["status"], "missing_sale")

    def test_adopt_flat_preserves_site_rate_and_rejects_ambiguous_models(self):
        rule = dict(FLASH, model="text", group="sale", speed="standard",
                    group_multiplier_ppm=1000000, speed_multiplier_ppm=1000000)
        config = {"version": {"pricing": 7}, "bindings": {},
                  "routing": {"routes": [dict(model="text", group="sale", speeds=["standard"])]},
                  "prices": {"rules": [rule]}}
        adopt = CATALOG["adopt_flat"]
        self.assertEqual(adopt(config, {}, ["text"])["text"]["rates"], FLASH["rates"])
        config["prices"]["rules"].append(dict(rule, group="other", rates=dict(rule["rates"], input=0)))
        with self.assertRaises(ValueError):
            adopt(config, {}, ["text"])
        with self.assertRaises(ValueError):
            adopt(config, {}, ["ghost"])


class Funding(unittest.TestCase):
    def setUp(self):
        from fractions import Fraction as F
        self.fees = dict(market_fx=F(1), processor_pct=F("3.9"), fixed_usd=F(".5"),
                         purchase_usd=F(100), purchase_pct=F("5.5"), purchase_min_usd=F(".8"),
                         multiplier=F("1.2"))
        self.policy = dict(min_credit_units=500000, settlement_per_usd_numerator=1,
                           settlement_per_usd_denominator=1, discounts={
                               "5000000": dict(numerator=96, denominator=100)})

    def test_minimum_fixed_fee_and_quantity_discount(self):
        from fractions import Fraction as F
        from check_topup_margin import calculate
        small = calculate(self.policy, 500000, **self.fees)
        self.assertEqual(small["net_usd"], F(".461"))
        exact = calculate(self.policy, 5000000, **self.fees)
        self.assertEqual(exact["amount_minor"], 960)
        self.assertLess(exact["remaining_usd"], 0)
        self.assertEqual(calculate(self.policy, 5000001, **self.fees)["amount_minor"], 1000)
        self.fees["multiplier"] = F("1.25")
        self.assertGreater(calculate(self.policy, 5000000, **self.fees)["remaining_usd"], 0)
        self.assertLess(calculate(self.policy, 5000000, coupon_pct=10, **self.fees)["remaining_usd"], 0)

    def test_fx_half_up_and_minimum_purchase_fee(self):
        from fractions import Fraction as F
        from check_topup_margin import calculate
        self.policy.update(settlement_per_usd_numerator=418769, settlement_per_usd_denominator=62500)
        self.fees.update(market_fx=F("6.7087"), purchase_usd=F(10))
        result = calculate(self.policy, 525509, **self.fees)
        self.assertEqual(result["amount_minor"], 704)
        self.assertEqual(result["cost_factor"], F("1.08"))
        self.fees["fixed_usd"] = F(2)
        self.assertIsNone(calculate(self.policy, 525509, **self.fees)["break_even"])
        with self.assertRaises(ValueError):
            calculate(self.policy, 500000, coupon_pct=100, **self.fees)


class OfficialMeters(unittest.TestCase):
    def test_distinct_lifetimes(self):
        from fractions import Fraction as F
        rates = MODELS["claude-fable-5-2"]["tiered"]["tiers"][0]["rates"]
        self.assertEqual([F(**rates[k]) for k in ("cache_write", "cache_write_1h")], [10, 16])
        for name in ("gpt-5.6-sol", "gpt-5.6-terra", "gpt-6-sol", "openai/gpt-6.3-astra"):
            low, high = MODELS[name]["tiered"]["tiers"]
            self.assertEqual(low["up_to_input_tokens"], 272000)
            self.assertEqual(F(**high["rates"]["cache_write_12h"]), 2 * F(**low["rates"]["cache_write_12h"]))

    def test_standard_openrouter_tariffs(self):
        # Compare individual standard endpoints before promotions. On 2026-12-18
        # Chutes quoted 0.0245 USD/MTok for cached 1214 input at 50% off.
        expected = {
            "deepseek/deepseek-v4.1-flash-1214": (350000, 1400000, 49000),
            "deepseek/deepseek-v4.1-flash-1214:tee": (600000, 1450000, 10000),
            "mistralai/mistral-5-flash": (210000, 600000, 25000),
            "mistralai/mistral-5-nano": (105000, 300000, 12500),
            "recursive/flint-v1.1:free": (0, 0, 0),
            "scaledown/toolcall-fast:free": (0, 0, 0),
        }
        for model, amounts in expected.items():
            with self.subTest(model=model):
                rates = MODELS[model]["rates"]
                self.assertEqual(tuple(rates[k] for k in ("input", "output", "cache_read")), amounts)
                self.assertEqual((rates["cache_write"], rates["request"]), (0, 0))


if __name__ == "__main__":
    unittest.main()
