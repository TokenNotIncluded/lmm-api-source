"""Incremental pricing safety and reference tariff boundaries."""
from fractions import Fraction
from pathlib import Path
import copy
import runpy
import unittest


ROOT = Path(__file__).resolve().parents[1]
CATALOG = runpy.run_path(str(ROOT / "scripts/model-price-catalog.py"))
PREVIEW = CATALOG["prepare_preview"]
MODELS = CATALOG["load_catalog"](ROOT / "config/model-prices/index.toml")


class PriceCatalog(unittest.TestCase):
    def setUp(self):
        self.config = {
            "version": {"routing": 8, "pricing": 2},
            "routing": {"version": 8, "routes": []},
            "prices": {"version": 2, "rules": []},
            "bindings": {"official_prices": {
                "models": {"keep": {"source": "existing"}},
                "group_multipliers_ppm": {"group": 1200000},
            }},
        }

    def test_merge_is_lossless_and_explicit_replace_is_available(self):
        original = copy.deepcopy(self.config)
        result = PREVIEW(self.config, MODELS)
        book = result["bindings"]["official_prices"]
        self.assertEqual(original, self.config)
        self.assertEqual(book["models"]["keep"], {"source": "existing"})
        self.assertEqual(book["group_multipliers_ppm"], {"group": 1200000})
        self.assertEqual(result["expected_version"], original["version"])
        self.assertEqual((result["routing"]["version"], result["prices"]["version"]), (9, 3))
        replaced = PREVIEW(self.config, MODELS, replace=True)
        self.assertNotIn("keep", replaced["bindings"]["official_prices"]["models"])

    def test_reject_empty_or_alias_collision(self):
        with self.assertRaises(ValueError):
            PREVIEW(self.config, {}, replace=True)
        self.config["bindings"]["official_prices"]["follows"] = {"gpt-6.3-astra": "keep"}
        with self.assertRaises(ValueError):
            PREVIEW(self.config, MODELS)

    def test_standard_astra_tariff(self):
        tariff = MODELS["gpt-6.3-astra"]["tiered"]
        self.assertEqual(tariff["revision"], 4)
        self.assertEqual([t.get("up_to_input_tokens") for t in tariff["tiers"]], [272000, None])
        for tier, expected in zip(tariff["tiers"], [(8, 40, "0.4", 10, 20), (16, 60, "0.8", 20, 40)]):
            fields = ("input", "output", "cache_read", "cache_write", "cache_write_12h")
            self.assertEqual([Fraction(**tier["rates"][k]) for k in fields], list(map(Fraction, expected)))

    def test_openrouter_micro_usd_per_million(self):
        for model, source in (("google/gemini-4-argon", (4000000, 20000000)),
                              ("deepseek/deepseek-v3.2-exp", (270000, 410000))):
            rates = MODELS[model]["rates"]
            self.assertEqual((rates["input"], rates["output"]), source)
            for amount in source:
                self.assertGreater(Fraction(amount * 1200000, 1000000), amount)


if __name__ == "__main__":
    unittest.main()
