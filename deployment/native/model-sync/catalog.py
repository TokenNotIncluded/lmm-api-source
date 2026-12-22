"""Reconcile new text model IDs, subject to a local policy and the active Core snapshot."""

import hashlib
import json
import math
import re
from copy import deepcopy
from fractions import Fraction

ORIGIN = "https://openrouter.ai/api/v1"
SLUG = re.compile(r"[a-z0-9][a-z0-9._-]*/[a-z0-9][a-z0-9._-]*(?::free|:tee)?")
METERS = {
    "input": "prompt",
    "output": "completion",
    "cache_read": "input_cache_read",
    "cache_write": "input_cache_write",
    "request": "request",
}
# Only ordinary text chat is sold. Native search/audio are not advertised.
EXTRA = {"internal_reasoning", "image", "audio", "input_audio_cache", "web_search"}
PROTOCOLS = {
    "paid": "openai_chat",
    "free": "openai_chat",
    "gpt": "openai_responses",
    "claude": "anthropic_messages",
}


class Hold(ValueError):
    """A catalog entry is ineligible for unattended publication."""


def require(ok, reason):
    if not ok:
        raise Hold(reason)


def digest(value):
    raw = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(raw.encode()).hexdigest()


def source_id(kind, model):
    if not isinstance(model, str) or len(model) > 160 or ".." in model:
        return None
    if kind == "gpt":
        return "openai/" + model if re.fullmatch(r"gpt-[0-9][0-9.]*(-[a-z0-9]+)*", model) else None
    if kind == "claude":
        # No guessing aliases, dates or a dot/dash conversion.
        return "anthropic/" + model if re.fullmatch(r"claude-[a-z]+-[0-9][0-9.-]*", model) else None
    if (
        not SLUG.fullmatch(model)
        or model.startswith("openrouter/")
        or model.endswith(("/fast", "/ultrafast", "/auto", "-latest"))
    ):
        return None
    if (kind == "free") == model.endswith(":free"):
        return model


def amount(v):
    # Reject exponents with unbounded magnitude before constructing a fraction.
    s = str(v)
    require(
        re.fullmatch(r"[0-9]{1,6}(\.[0-9]{1,24})?([eE][-+]?[0-9]{1,2})?", s),
        "invalid_amount",
    )
    value = Fraction(s)
    require(0 <= value <= 10, "amount_out_of_range")
    return value


def rate_rows(pricing, free):
    overrides = pricing.get("overrides", [])
    require(isinstance(overrides, list) and len(overrides) <= 64, "invalid_overrides")
    # Multiple providers can use independent weekday and time-of-day schedules.
    # Keep a uniform per-meter ceiling over those windows. Never use only the off-peak price.
    if any("utc_days" in a or "utc_start" in a for a in overrides):
        base = {k: v for k, v in pricing.items() if k != "overrides"}
        options = [rate_rows(base, free)[0]]
        for alt in overrides:
            require(
                not {"min_prompt_tokens", "overrides"}.intersection(alt)
                and ("utc_days" in alt or "utc_start" in alt),
                "mixed_tiers",
            )
            fill = {k: v for k, v in alt.items() if k not in {"utc_start", "utc_end", "utc_days"}}
            options.append(rate_rows({**base, **fill}, free)[0])
        return {0: {k: max(row[k] for row in options) for k in METERS}}
    rows = {0: pricing}
    for alt in overrides:
        boundary = alt["min_prompt_tokens"]
        require(
            type(boundary) is int
            and 0 < boundary <= 100_000_000
            and boundary not in rows
            and "overrides" not in alt,
            "unsupported_tier",
        )
        rows[boundary] = {**pricing, **alt}
    require(len(rows) <= 12, "too_many_tiers")
    result = {}
    for start, p in sorted(rows.items()):
        require("prompt" in p and "completion" in p, "incomplete_price")
        discount = amount(p.get("discount", 0))
        require(discount < 1, "temporary_free")
        for k, v in p.items():
            if k in {"overrides", "discount", "min_prompt_tokens"}:
                continue
            value = amount(v)
            require(
                not value or (not free and (k in METERS.values() or k in EXTRA)),
                "unknown_fee",
            )
        require(
            amount(p.get("internal_reasoning", 0)) <= amount(p["completion"])
            and amount(p.get("image", 0)) <= amount(p["prompt"])
            and amount(p.get("request", 0)) == 0,
            "non_token_meter",
        )
        rates = {
            k: math.ceil(amount(p.get(v, 0)) * 10**12 / (1 - discount)) for k, v in METERS.items()
        }
        require(max(rates.values()) <= 1_000_000_000, "rate_cap")
        require(
            not any(rates.values()) if free else rates["input"] > 0 and rates["output"] > 0,
            "free_paid_mismatch",
        )
        result[start] = rates
    return result


def positive(v):
    require(type(v) is int and 0 < v <= 100_000_000, "bad_limits")
    return v


def quote(mid, summary, endpoints, limits):
    free = mid.endswith(":free")
    require(summary["id"] == mid and not summary.get("expiration_date"), "unavailable")
    arch = summary["architecture"]
    require(
        arch["output_modalities"] == ["text"] and "text" in arch["input_modalities"],
        "not_text",
    )
    active = [
        e
        for e in endpoints
        if type(e["status"]) is int
        and e["status"] == 0
        and e.get("service_tier") in (None, "standard")
    ]
    require(active and all(e["model_id"] == mid for e in active), "no_matching_endpoint")
    tables = [rate_rows(e["pricing"], free) for e in active]
    # Include the published minimum. Never use a single provider's introductory price.
    tables.append(rate_rows(summary["pricing"], free))
    boundaries = sorted(set().union(*tables))
    prices = []
    for n, start in enumerate(boundaries):
        rows = [t[max(i for i in t if i <= start)] for t in tables]
        rates = {k: max(r[k] for r in rows) for k in METERS}
        prices.append((boundaries[n + 1] if n + 1 < len(boundaries) else None, rates))
    price = {
        "billing_mode": "tokens",
        "source": ORIGIN + "/models/" + mid + "/endpoints",
        "source_unit": "micro-USD/1M text tokens (standard endpoint ceiling, before discounts)",
        "rates": prices[0][1],
    }
    if len(prices) > 1:
        require(len(prices) <= 12, "too_many_tiers")
        tiers = []
        for end, rates in prices:
            exact = {
                k: {"numerator": v, "denominator": 1_000_000}
                for k, v in rates.items()
                if k != "request"
            }
            exact["cache_write_12h"] = exact["cache_write"]
            tiers.append({"up_to_input_tokens": end, "rates": exact})
        price.update(
            billing_mode="tiered_decimal",
            rates=dict.fromkeys(METERS, 0),
            tiered=dict(
                revision=4,
                tiers=tiers,
                uses_cache_read=True,
                uses_cache_write=True,
                uses_cache_write_12h=True,
                source_digest=digest([mid, prices]),
            ),
        )
    top = summary["top_provider"]
    window = min(
        positive(summary["context_length"]),
        positive(top["context_length"]),
        *(positive(e["context_length"]) for e in active),
    )
    out = min(
        [positive(limits["max_output_tokens"]), window]
        + [
            positive(v)
            for v in [top["max_completion_tokens"]] + [e["max_completion_tokens"] for e in active]
            if v is not None
        ]
    )
    require(
        any(e.get("max_completion_tokens") for e in active) or top["max_completion_tokens"],
        "missing_output_limit",
    )
    inp = min(
        [window, positive(limits["input_token_ceiling"])]
        + [
            positive(e["max_prompt_tokens"])
            for e in active
            if e.get("max_prompt_tokens") is not None
        ]
    )
    inputs = arch["input_modalities"]
    parameters = summary["supported_parameters"]
    require(isinstance(inputs, list) and isinstance(parameters, list), "invalid_capabilities")
    params = set(parameters)
    available = set(inputs)
    for endpoint in active:
        for field, common in (("supported_parameters", params), ("input_modalities", available)):
            if field in endpoint:
                require(isinstance(endpoint[field], list), "invalid_endpoint_capabilities")
                common.intersection_update(endpoint[field])
    require("text" in available, "not_text")
    metadata = dict(
        context_window=window,
        input_modalities=[m for m in ("text", "image", "video") if m in available],
        output_modalities=["text"],
        reasoning=bool(params & {"reasoning", "include_reasoning", "reasoning_effort"}),
        tool_call="tools" in params,
    )
    return price, dict(metadata=metadata, max_input_tokens=inp, max_output_tokens=out)


def channel(pair, p):
    d, b = pair
    r = d["routing"]
    cid = p["id"]
    u = next((u for u in r["upstreams"] if u["id"] == cid), None)
    expected = ORIGIN if p["kind"] in ("paid", "free") else p.get("origin", "")
    require(re.fullmatch(r"https://[a-z0-9.-]+/(?:api/)?v1", expected), "unapproved_origin")
    require(
        u and u["enabled"] and u["endpoint"] == expected and u["protocol"] == PROTOCOLS[p["kind"]],
        "inactive_or_changed_channel",
    )
    require(
        any(g["name"] == p["group"] and g["enabled"] for g in r["groups"]),
        "inactive_group",
    )
    require(
        b["official_prices"]["group_multipliers_ppm"].get(p["group"]) == p["multiplier_ppm"],
        "changed_multiplier",
    )
    require(p["group"] in b["channel_groups"].get(str(cid), [p["group"]]), "changed_group")
    route = next((v for v in r["routes"] if v["id"] == p["template"]), None)
    require(
        route
        and route["enabled"]
        and route["group"] == p["group"]
        and route["speeds"] == ["standard"]
        and len(route["targets"]) == 1,
        "invalid_template",
    )
    target = route["targets"][0]
    require(
        target["upstream_id"] == cid
        and target["enabled"]
        and target["speeds"] == ["standard"]
        and target["payload"] == ("open_router" if expected == ORIGIN else "adapt"),
        "invalid_target",
    )
    context = next(
        (
            x
            for x in b["contexts"]
            if x["upstream_id"] == cid and x["upstream_model"] == target["upstream_model"]
        ),
        None,
    )
    require(
        context
        and context["endpoint"] == expected
        and context["protocol"] == u["protocol"]
        and not context.get("grounding"),
        "invalid_contract",
    )
    return u, route, context


def bootstrap(pair, policies):
    # Persist a floor independent of discovery-only refreshes in the admin console.
    d, b = pair
    ignored = {}
    for p in policies:
        key = str(p["id"])
        disc = b["discoveries"][key]
        require(disc["models"], "empty_starting_catalog")
        ignored[key] = sorted(
            set(disc["models"])
            | set(disc.get("pending_models", []))
            | {r["model"] for r in d["routing"]["routes"] if r["group"] == p["group"]}
        )
    return {"format": 1, "ignored": ignored, "owned": {}, "cursor": 0}


def ownership(pair, model):
    d, b = pair
    routes = [r for r in d["routing"]["routes"] if r["model"] == model]
    return digest(
        [
            b["official_prices"]["models"].get(model),
            routes,
            [r for r in d["pricing"]["rules"] if r["model"] == model],
            [c for c in b["contexts"] if c["upstream_model"] == model],
        ]
    )


def candidates(pair, policies, state, observations):
    d, b = pair
    active = []
    for p in policies:
        cid = p["id"]
        key = str(cid)
        ignored = set(state["ignored"][key])
        ignored.update(b["discoveries"][key].get("pending_models", []))
        ignored.update(r["model"] for r in d["routing"]["routes"] if r["group"] == p["group"])
        ignored.update(c["upstream_model"] for c in b["contexts"] if c["upstream_id"] == cid)
        state["ignored"][key] = sorted(ignored)
        if cid not in observations:
            continue
        models = set(observations[cid]["models"])
        for mid in sorted(models - ignored):
            source = source_id(p["kind"], mid)
            if source:
                active.append((p, mid, source, False))
        for mid in sorted(models & state["owned"].keys()):
            if state["owned"][mid] != ownership(pair, mid):
                del state["owned"][mid]
            elif any(
                r["group"] == p["group"] and r["model"] == mid and r["enabled"]
                for r in d["routing"]["routes"]
            ):
                source = source_id(p["kind"], mid)
                if source:
                    active.append((p, mid, source, True))
    return active


CAPABILITIES = ("input_modalities", "tool_call", "reasoning")


def capability_context(contexts, policy, mid):
    matches = [x for x in contexts if x["upstream_id"] == policy["id"] and x["upstream_model"] == mid]
    if len(matches) == 1 and matches[0].get("contract_revision", "").startswith("auto-"):
        return matches[0]


def proposal(pair, items, observations, now):
    doc, b = deepcopy(pair)
    routing, prices = doc["routing"], doc["pricing"]
    routes = routing["routes"]
    official = b["official_prices"]["models"]
    next_route = max(r["id"] for r in routes) + 1
    next_target = max(t["id"] for r in routes for t in r["targets"]) + 1
    for item in items:
        p, mid, price = item["policy"], item["model"], item["price"]
        if item.get("rule_only") or item.get("preserve_meter"):
            require(
                (mid not in official or item.get("preserve_meter")) and item["refresh"],
                "unexpected_legacy_price",
            )
            rule = next(
                r
                for r in prices["rules"]
                if r["model"] == mid and r["group"] == p["group"] and r["speed"] == "standard"
            )
            rule["tiered"] = price["tiered"]
            if item.get("preserve_meter"):
                official[mid] = price
        else:
            official[mid] = price
        if item["refresh"]:
            if item.get("capabilities"):
                ctx = capability_context(b["contexts"], p, mid)
                require(ctx is not None, "missing_auto_context")
                ctx["metadata"].update(item["capabilities"])
            continue
        cid = p["id"]
        _, route, ctx = deepcopy(channel(pair, p))
        require(
            not any(v["group"] == p["group"] and v["model"] == mid for v in routes),
            "occupied",
        )
        route.update(id=next_route, model=mid)
        route["targets"][0].update(id=next_target, upstream_model=mid)
        routes.append(route)
        next_route += 1
        next_target += 1
        if p["kind"] == "gpt":
            ctx.update(
                missing_cached_tokens_is_zero=False,
                missing_cache_creation_tokens_is_zero=False,
            )
        ctx.update(
            upstream_model=mid,
            contract_revision="auto-" + digest([cid, mid, item["limits"]])[:24],
            **item["limits"],
        )
        b["contexts"].append(ctx)
        obs = observations[cid]
        require(
            mid in obs["models"] and 0 <= now - obs["observed_at"] <= 600,
            "stale_inventory",
        )
        disc = b["discoveries"][str(cid)]
        require(disc["observed_at"] <= obs["observed_at"], "older_catalog")
        disc.update(obs)
    old = {"routing": routing["version"], "pricing": prices["version"]}
    routing["version"] += 1
    prices["version"] += 1
    return dict(
        expected_version=old,
        routing=routing,
        prices=prices,
        bindings=b,
        reason="catalog-refresh",
    )


def choose(pair, state, p, model, refresh, offered, limits, table):
    d, b = pair
    book = b["official_prices"]
    current = book["models"].get(model)
    require(
        model not in book.get("follows", {}) and model not in book.get("follows", {}).values(),
        "price_link",
    )
    require(not b.get("price_drafts"), "active_price_draft")
    if not refresh:
        require(
            not any(
                r["group"] == p["group"] and r["model"] == model for r in d["pricing"]["rules"]
            ),
            "preconfigured_rule",
        )
    capabilities = None
    if refresh:
        require(state["owned"].get(model) == ownership(pair, model), "operator_change")
        if p["kind"] in ("paid", "free") and limits:
            ctx = capability_context(b["contexts"], p, model)
            if ctx and ctx.get("metadata"):
                update = {k: limits["metadata"][k] for k in CAPABILITIES}
                if any(ctx["metadata"].get(k) != v for k, v in update.items()):
                    capabilities = update
        if table(current) == table(offered):
            if not capabilities:
                return
            offered = current
        previous, updated = table(current), table(offered)
        require(previous.keys() == updated.keys(), "tier_change")
        for start, row in previous.items():
            for key, value in row.items():
                new = updated[start][key]
                require(value / 2 <= new <= value * 2, "large_price_change")
    elif current:
        # An operator-supplied tariff wins. Do not replace it even if the other group is new.
        approved, reference = table(current), table(offered)
        require(approved.keys() == reference.keys(), "price_conflict")
        for start, row in reference.items():
            require(
                all(
                    approved[start].get(k) == v
                    for k, v in row.items()
                    if k not in ("cache_write_12h", "request")
                ),
                "price_conflict",
            )
            if p["kind"] == "free":
                require(not any(approved[start].values()), "paid_existing")
            if p["kind"] == "claude":
                require(approved[start].get("cache_write_1h", 0) > 0, "missing_cache_tier")
        offered = current
    else:
        require(
            p["kind"] != "claude"
            or (
                offered.get("tiered", {}).get("uses_cache_write_1h")
                and offered["source"].startswith("https://platform.claude.com/")
            ),
            "requires_anthropic_cache_tariff",
        )
        require(
            not any(r["model"] == model for r in d["pricing"]["rules"]),
            "unmanaged_price",
        )
    return dict(
        policy=p,
        model=model,
        price=offered,
        limits=limits,
        capabilities=capabilities,
        refresh=refresh,
        managed=refresh or current is None or state["owned"].get(model) == ownership(pair, model),
    )


def record_success(state, before, after, items):
    for i in items:
        if i.get("reference"):
            mid = i["model"]
            state.setdefault("inventory", {})[mid] = digest(
                after[1]["official_prices"]["models"][mid]
            )
            continue
        if i["policy"]["kind"] == "vendor":
            continue
        key, model = str(i["policy"]["id"]), i["model"]
        if not i["refresh"]:
            state["ignored"][key] = sorted(set(state["ignored"][key]) | {model})
        if i["managed"] and (
            model in state["owned"]
            or not any(r["model"] == model for r in before[0]["pricing"]["rules"])
        ):
            state["owned"][model] = ownership(after, model)
        else:
            state["owned"].pop(model, None)
