#!/usr/bin/env python3
"""Stress-test configured wallet denominations, processor fees, FX and upstream funding."""
import argparse
from fractions import Fraction as F
import json
from pathlib import Path
import sys
import tomllib


def half_up(x):
    return int(x + F(1, 2))


def calculate(policy, units, *, market_fx, processor_pct, fixed_usd,
              purchase_usd, purchase_pct, purchase_min_usd, multiplier, coupon_pct=0):
    if (not 0 <= processor_pct < 100 or not 0 <= coupon_pct < 100
            or min(fixed_usd, purchase_pct, purchase_min_usd) < 0
            or min(purchase_usd, multiplier, market_fx, units) <= 0):
        raise ValueError("invalid fee, amount or ratio")
    fx = F(policy["settlement_per_usd_numerator"], policy["settlement_per_usd_denominator"])
    face = F(units, 500000)
    # The Core lookup is an exact quantity match, not a sliding scale.
    entry = policy.get("discounts", {}).get(str(units))
    paid = F(entry["numerator"], entry["denominator"]) if entry else F(1)
    if fx <= 0 or not 0 < paid <= 1 or units < policy.get("min_credit_units", 1):
        raise ValueError("invalid or unavailable denomination")
    minor = half_up(face * 100 * fx * paid * (1 - F(coupon_pct, 100)))
    if minor <= 0:
        raise ValueError("zero-value payment")
    proceeds = F(minor, 100) / market_fx * (1 - F(processor_pct, 100)) - fixed_usd
    supplier = 1 + max(F(purchase_pct, 100), purchase_min_usd / F(purchase_usd))
    retained = proceeds / face
    floor = supplier / retained if retained > 0 else None
    return dict(amount_minor=minor, net_usd=proceeds, retained=retained,
                cost_factor=supplier, break_even=floor,
                remaining_usd=proceeds - face * supplier / multiplier)


def show(value):
    return None if value is None else f"{float(value):.6f}"


def scenarios(channels, cny_per_usd, **fees):
    rows = []
    for channel in channels:
        if not channel.get("enabled", True) or not channel.get("credit_quote"):
            continue
        currency = channel["currency"]
        if currency not in ("USD", "CNY"):
            raise ValueError("supply a conversion for each active currency")
        policy = channel["credit_quote"]
        minimum = policy["min_credit_units"]
        amounts = {minimum} | {int(x) for x in policy.get("discounts", {}) if int(x) >= minimum}
        for units in sorted(amounts):
            result = calculate(policy, units, market_fx=F(1) if currency == "USD" else cny_per_usd,
                               **fees)
            if result["amount_minor"] > channel["max_amount_minor"]:
                continue
            rows.append(dict(channel=channel["id"], currency=currency, credits=units,
                             amount_minor=result.pop("amount_minor"),
                             below_cost=result["remaining_usd"] < 0,
                             **{k: show(v) for k, v in result.items()}))
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("payment_config", type=Path, help="read locally, credentials are never printed")
    p.add_argument("--cny-per-usd", type=F, required=True)
    p.add_argument("--multiplier", type=F, required=True, help="retail rate divided by supplier price")
    p.add_argument("--processor-pct", type=F, required=True)
    p.add_argument("--fixed-usd", type=F, required=True)
    p.add_argument("--purchase-usd", type=F, required=True)
    p.add_argument("--purchase-pct", type=F, required=True)
    p.add_argument("--purchase-min-usd", type=F, required=True)
    p.add_argument("--coupon-pct", type=F, default=F(0))
    opts = vars(p.parse_args())
    try:
        config = tomllib.loads(opts.pop("payment_config").read_text())
        rows = scenarios(config["channels"], **opts)
    except (OSError, TypeError, ValueError, KeyError, ZeroDivisionError):
        p.error("cannot evaluate configuration and fee assumptions")
    print(json.dumps(dict(assumptions={k: str(v) for k, v in opts.items()}, rows=rows),
                     ensure_ascii=False, indent=2))
    return 0 if rows and all(not row["below_cost"] for row in rows) else 1


if __name__ == "__main__":
    sys.exit(main())
