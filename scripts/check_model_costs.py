#!/usr/bin/env python3
"""Compare active Core text rates with a reviewed supplier catalog. No network or writes."""
import argparse
from fractions import Fraction
import json
from pathlib import Path
import runpy
import sys


CATALOG = runpy.run_path(str(Path(__file__).with_name("model-price-catalog.py")))
PPM = 1_000_000


def integer(v, minimum=0):
    if type(v) is not int or v < minimum:
        raise ValueError("invalid amount or multiplier")
    return v


def table(rule):
    tariff = rule.get("tiered")
    if rule.get("rounding") or rule.get("billing_mode", "tokens") not in (
            "tokens", "tiered_decimal", "official_flat"):
        raise ValueError("unsupported meter")
    if not tariff:
        if rule.get("billing_mode", "tokens") != "tokens":
            raise ValueError("missing tariff")
        return {0: {k: Fraction(integer(rule["rates"][k]), PPM)
                    for k in ("input", "output", "cache_read", "cache_write", "request")}}
    if tariff.get("calendar") or tariff["revision"] not in (1, 2, 3, 4):
        raise ValueError("calendar or unknown tariff")
    result = {}
    start = 0
    for row in tariff["tiers"]:
        if start is None:
            raise ValueError("misordered tiers")
        rates = row["rates"]
        if not {"input", "output", "cache_read", "cache_write"} <= rates.keys():
            raise ValueError("incomplete tariff")
        result[start] = {k: Fraction(integer(v["numerator"]), integer(v["denominator"], 1))
                         for k, v in rates.items() if v is not None}
        if not tariff.get("uses_cache_read"):
            result[start]["cache_read"] = result[start]["input"]
        if not tariff.get("uses_cache_write"):
            result[start]["cache_write"] = result[start]["input"]
        end = row.get("up_to_input_tokens")
        start = None if end is None else integer(end, start) + 1
    if start is not None:
        raise ValueError("unbounded final tier required")
    return result


def compare(rule, supplier, retained_ppm=PPM, cost_ppm=PPM):
    if integer(retained_ppm, 1) > PPM:
        raise ValueError("net proceeds cannot exceed face value")
    sale, cost = table(rule), table(supplier)
    factor = Fraction(integer(rule["group_multiplier_ppm"]) * integer(rule["speed_multiplier_ppm"], 1)
                      * retained_ppm, PPM**2 * integer(cost_ppm, 1))
    ratios = []
    below, unknown = set(), set()
    for start in sorted(sale.keys() | cost.keys()):
        if start in sale:
            selling = sale[start]
        if start in cost:
            buying = cost[start]
        for field, amount in buying.items():
            if not amount:
                continue
            if field not in selling:
                unknown.add(field)
                continue
            ratio = selling[field] * factor / amount
            ratios.append(ratio)
            if ratio < 1:
                below.add(field)
    if below:
        status = "below_cost"
    elif unknown or not ratios:
        status = "review"
    else:
        status = "covered_text_rates"
    return {"status": status, "below": sorted(below), "unmatched": sorted(unknown),
            "min_net_to_cost": str(min(ratios)) if ratios else None}


def audit(config, costs, channel, retained_ppm=PPM, cost_ppm=PPM):
    routing = config["routing"]
    if not any(u["id"] == channel and u["enabled"] for u in routing["upstreams"]):
        raise ValueError("unknown or disabled upstream")
    groups = {g["name"] for g in routing["groups"] if g["enabled"]}
    rules = {}
    for rule in config["prices"]["rules"]:
        key = (rule["model"], rule["group"], rule["speed"])
        if key in rules:
            raise ValueError("ambiguous selling price")
        rules[key] = rule
    rows = []
    for route in routing["routes"]:
        if not route["enabled"] or route["group"] not in groups:
            continue
        for t in route["targets"]:
            if t["upstream_id"] != channel or not t["enabled"]:
                continue
            for speed in sorted(set(route["speeds"]) & set(t["speeds"])):
                key = route["model"], route["group"], speed
                model = t["upstream_model"]
                row = dict(model=key[0], group=key[1], speed=speed, upstream_model=model)
                if key not in rules:
                    row["status"] = "missing_sale"
                elif model not in costs:
                    row["status"] = "missing_cost"
                else:
                    try:
                        row.update(compare(rules[key], costs[model], retained_ppm, cost_ppm))
                    except (TypeError, KeyError, ValueError, ZeroDivisionError):
                        row["status"] = "unsupported"
                rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("configuration", type=Path, help="Core GET configuration or read-back from a test release")
    parser.add_argument("costs", type=Path, help="reviewed supplier TOML index keyed by upstream model ID")
    parser.add_argument("--channel", type=int, required=True)
    parser.add_argument("--retained-ppm", type=int, default=PPM, help="net proceeds per million face units")
    parser.add_argument("--cost-ppm", type=int, default=PPM, help="supplier cost per million quoted units")
    a = parser.parse_args()
    try:
        if not 0 < a.retained_ppm <= PPM or a.cost_ppm <= 0:
            raise ValueError("invalid multipliers")
        config = CATALOG["read_config"](a.configuration)
        costs = CATALOG["load_catalog"](a.costs)
        rows = audit(config, costs, a.channel, a.retained_ppm, a.cost_ppm)
    except (KeyError, OSError, TypeError, ValueError) as exc:
        parser.error(str(exc))
    print(json.dumps(dict(channel=a.channel, retained_ppm=a.retained_ppm,
                          cost_ppm=a.cost_ppm, rows=rows), ensure_ascii=False, indent=2))
    return 0 if rows and all(row["status"] == "covered_text_rates" for row in rows) else 1


if __name__ == "__main__":
    sys.exit(main())
