"""Guarded native release and independent projection checks. All SQL data is hex encoded."""

import json
from fractions import Fraction
import subprocess
from copy import deepcopy

from catalog import CAPABILITIES, capability_context, require
from check_model_costs import compare, table


def db_value(value):
    body = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode().hex()
    return "convert_from(decode('" + body + "','hex'),'UTF8')::jsonb"


SNAPSHOT = """
WITH active AS MATERIALIZED (SELECT public.routing_control_read() AS doc),
     snapshot AS MATERIALIZED (
       SELECT jsonb_build_array(doc,public.routing_control_bindings((doc#>>'{routing,version}')::bigint)) AS pair
       FROM active
     )
SELECT jsonb_build_object('pair',pair,'digest',encode(sha256(convert_to(pair::text,'UTF8')),'hex'))
FROM snapshot;
"""


def execute(database, sql):
    p = subprocess.run(
        [
            "/usr/bin/runuser",
            "-u",
            "postgres",
            "--",
            "/usr/bin/psql",
            "-XqAtw",
            "-v",
            "ON_ERROR_STOP=1",
            "-d",
            database,
        ],
        input=sql,
        capture_output=True,
        text=True,
        timeout=45,
    )
    require(p.returncode == 0, "database_rejected_snapshot_or_publication")
    return p.stdout.strip()


def snapshot(database):
    return json.loads(
        execute(
            database,
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;\n"
            "SET LOCAL ROLE lmm_core_owner; SET LOCAL statement_timeout='6s';\n"
            + SNAPSHOT
            + "ROLLBACK;",
        )
    )


def versions(pair):
    return tuple(pair[0][k]["version"] for k in ("routing", "pricing"))


def rollback_pair(before):
    result = deepcopy(before)
    for k in ("routing", "pricing"):
        result[0][k]["version"] += 2
    return result


def transaction(before, after, commit=False):
    v, p = versions(before)
    require(
        type(v) is int and type(p) is int and versions(after) == (v + 1, p + 1),
        "invalid_version",
    )
    payload = db_value([before, after])
    return f"""BEGIN;
SET LOCAL ROLE lmm_core_owner;
SET LOCAL lock_timeout='3s';
SET LOCAL statement_timeout='20s';
SELECT pg_advisory_xact_lock(hashtextextended('lmm:catalog-sync',0));
SELECT pg_advisory_xact_lock(7813021223821273137);
SELECT public.routing_control_balance_lock();
DO $release$
DECLARE
 bundle jsonb := {payload};
 candidate jsonb := bundle->1;
 current_doc jsonb := public.routing_control_read();
 current_bindings jsonb := public.routing_control_bindings({v});
BEGIN
 IF jsonb_build_array(current_doc,current_bindings) IS DISTINCT FROM bundle->0
 OR candidate#>'{{0,routing,upstreams}}' IS DISTINCT FROM current_doc#>'{{routing,upstreams}}'
 OR candidate#>'{{0,routing,groups}}' IS DISTINCT FROM current_doc#>'{{routing,groups}}'
 OR candidate#>'{{1,official_prices,group_multipliers_ppm}}' IS DISTINCT FROM current_bindings#>'{{official_prices,group_multipliers_ppm}}'
 THEN RAISE EXCEPTION 'snapshot changed'; END IF;
 PERFORM public.routing_control_publish(candidate#>'{{0,routing}}',candidate#>'{{0,pricing}}',candidate->1,{v},{p});
 INSERT INTO core_channels.route_health
   (routing_version,channel_id,credential_id,credential_revision,disabled_scope,reason,status_code,last_probe_at,latency_ms,next_probe_at,generation)
 SELECT {v + 1},channel_id,credential_id,credential_revision,disabled_scope,reason,status_code,last_probe_at,latency_ms,greatest(next_probe_at,lease_until),generation+1
 FROM core_channels.route_health WHERE routing_version={v};
 IF jsonb_build_array(public.routing_control_read(),public.routing_control_bindings({v + 1})) IS DISTINCT FROM candidate
 THEN RAISE EXCEPTION 'release readback mismatch'; END IF;
END
$release$;
{"COMMIT" if commit else "ROLLBACK"};
"""


def selector(r):
    return r["group"], r["model"], r["speed"]


def check_diff(before, request, after, items):
    d, b = before
    newdoc, newb = after
    reference = {i["model"] for i in items if i.get("reference")}
    occupied = {r["model"] for r in d["routing"]["routes"] + d["pricing"]["rules"]}
    require(not reference.intersection(occupied), "reference_changed_active_model")
    expected = {
        (i["policy"]["group"], i["model"], "standard"): i for i in items if not i.get("reference")
    }
    require(items and len(expected) + len(reference) == len(items), "duplicate_selector")
    added = {k[:2] for k, v in expected.items() if not v["refresh"]}
    r = request["routing"]
    require(
        newdoc == {**d, "routing": r, "pricing": newdoc["pricing"]}
        and r
        == {
            **d["routing"],
            "version": d["routing"]["version"] + 1,
            "routes": r["routes"],
        },
        "unexpected_routing_change",
    )
    old = d["routing"]["routes"]
    require(
        r["routes"][: len(old)] == old
        and len(r["routes"]) == len(old) + len(added)
        and {(v["group"], v["model"]) for v in r["routes"][len(old) :]} == added,
        "unexpected_route",
    )
    require(
        newb == request["bindings"]
        and newb
        == {
            **b,
            "official_prices": newb["official_prices"],
            "contexts": newb["contexts"],
            "discoveries": newb["discoveries"],
        },
        "unexpected_bindings",
    )
    expected_contexts = deepcopy(b["contexts"])
    for item in items:
        update = item.get("capabilities")
        if update:
            ctx = capability_context(expected_contexts, item["policy"], item["model"])
            require(
                item["refresh"] and item["policy"]["kind"] in ("paid", "free")
                and ctx is not None and set(update) == set(CAPABILITIES)
                and all(update[k] == item["limits"]["metadata"][k] for k in CAPABILITIES),
                "unexpected_capabilities",
            )
            ctx["metadata"].update(update)
    require(
        newb["contexts"][: len(b["contexts"])] == expected_contexts
        and len(newb["contexts"]) == len(b["contexts"]) + len(added),
        "unexpected_context",
    )
    book = b["official_prices"]
    require(
        newb["official_prices"]
        == {
            **book,
            "models": {
                **book["models"],
                **{i["model"]: i["price"] for i in items if not i.get("rule_only")},
            },
        },
        "unexpected_base_price",
    )
    for key, disc in b["discoveries"].items():
        current = newb["discoveries"][key]
        if current != disc:
            require(
                any(str(i["policy"]["id"]) == key and not i["refresh"] for i in items)
                and current.get("pending_models", []) == disc.get("pending_models", []),
                "unexpected_discovery",
            )
    rules = newdoc["pricing"]["rules"]
    require(
        newdoc["pricing"]
        == {**d["pricing"], "version": d["pricing"]["version"] + 1, "rules": rules},
        "unexpected_price_document",
    )
    previous = {selector(x): x for x in d["pricing"]["rules"]}
    actual = {selector(x): x for x in rules}
    require(
        len(previous) == len(d["pricing"]["rules"])
        and len(actual) == len(rules)
        and actual.keys() == previous.keys() | expected.keys()
        and all(actual[k] == v for k, v in previous.items() if k not in expected),
        "unexpected_price_rule",
    )
    for k, item in expected.items():
        rule = actual[k]
        policy = item["policy"]
        require(
            rule["group_multiplier_ppm"] == policy["multiplier_ppm"]
            and rule["speed_multiplier_ppm"] == 1_000_000
            and rule["billing_mode"] == "tiered_decimal",
            "wrong_multiplier_or_tariff",
        )
        if policy["kind"] == "vendor":
            # Compare the full calendar, cache lifetimes, selectors and any
            # additional fields, including those outside flat-rate audits.
            require(
                k in previous and rule == {**previous[k], "tiered": item["price"]["tiered"]},
                "unexpected_official_rule",
            )
            continue
        sale = table(rule)
        source = table(item["price"])
        require(
            sale.keys() == source.keys()
            and all(
                sale[n].get(meter, 0) == v for n, row in source.items() for meter, v in row.items()
            ),
            "compiled_rate_mismatch",
        )
        if policy["kind"] == "free":
            require(
                not any(v for row in sale.values() for v in row.values()),
                "paid_free_rule",
            )
        if policy["kind"] == "paid":
            result = compare(rule, item["price"], retained_ppm=900000, cost_ppm=1080000)
            require(result["status"] == "covered_text_rates", "insufficient_text_margin")


def validate(web, sql, before, request, items):
    path = "/core/v1/admin/routing/configuration"

    def current():
        return web(path)["data"]

    baseline = current()
    require(
        baseline["routing"] == before[0]["routing"]
        and baseline["prices"] == before[0]["pricing"]
        and baseline["bindings"] == before[1],
        "invalid_clone",
    )

    def projection():
        page = web("/core/v1/pricing/session")
        return {(m["group"], m["model"]): m for m in page["models"]}

    prior = projection()
    preview = web(path + "/preview", request)["data"]
    proof = preview["confirmation_digest"]
    web(path, {**request, "confirmation_digest": proof}, method="PUT")
    saved = current()
    result = json.loads(sql(SNAPSHOT))
    after = result["pair"]
    require(
        [saved["routing"], saved["prices"], saved["bindings"]]
        == [after[0]["routing"], after[0]["pricing"], after[1]],
        "readback_mismatch",
    )
    check_diff(before, request, after, items)
    visible = projection()
    for i in items:
        if i.get("reference"):
            require(not any(m == i["model"] for g, m in visible), "reference_exposed")
            continue
        key = (i["policy"]["group"], i["model"])
        if i["refresh"]:
            # Preserve every projected field except the explicitly reviewed metadata delta.
            if key not in prior:
                require(
                    not i.get("expect_projection", True) and key not in visible,
                    "hidden_price_projection",
                )
                continue
            old, m = deepcopy(prior[key]), visible[key]
            if i.get("capabilities"):
                old["metadata"].update(i["capabilities"])
            require(
                all(
                    old.get(k) == m.get(k)
                    for k in (
                        "apis",
                        "metadata",
                        "unavailable_reason",
                        "upstream_model",
                    )
                ),
                "route_projection_changed",
            )
            price = m["token_price"]
            require(
                price
                and price["currency"] == "USD"
                and price["unit"] == "million_tokens"
                and Fraction(str(price["group_multiplier"]))
                == Fraction(i["policy"]["multiplier_ppm"], 1_000_000),
                "price_projection_mismatch",
            )
            effective = price.get("constant_token_rates")
            if effective:
                raw = i["price"]["tiered"]["tiers"][0]["rates"] if "tiered" in i["price"] else None
                for field in ("input", "output", "cache_read"):
                    exact = effective.get(field)
                    if exact is None:
                        continue
                    base = (
                        Fraction(raw[field]["numerator"], raw[field]["denominator"])
                        if raw
                        else Fraction(i["price"]["rates"][field], 1_000_000)
                    )
                    require(
                        Fraction(int(exact["numerator"]), int(exact["denominator"]))
                        == base * Fraction(i["policy"]["multiplier_ppm"], 1_000_000),
                        "wrong_display_rate",
                    )
        else:
            m = visible[key]
            require(
                m["apis"]
                and m["token_price"]
                and not m.get("unavailable_reason")
                and m["metadata"]["context_window"]
                and m["metadata"]["max_output_tokens"],
                "projection_error",
            )
    # Exercise the exact transaction on the disposable database, including
    # recovery with monotonically increasing release numbers.
    restored = rollback_pair(before)
    sql(transaction(after, restored, True))
    bumped = rollback_pair(after)
    sql(transaction(restored, bumped, True))
    require(json.loads(sql(SNAPSHOT))["pair"] == bumped, "failed_replay")
    return result, proof
