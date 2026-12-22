"""Run with python3 -B -m unittest discover in this directory. Entirely offline."""

import sys
import unittest
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

# The installed job vendors the exact same two files as siblings.
sys.path.append(str(Path(__file__).resolve().parents[3] / "scripts"))
from catalog import (
    ORIGIN,
    Hold,
    bootstrap,
    candidates,
    channel,
    choose,
    ownership,
    proposal,
    quote,
    rate_rows,
    record_success,
    source_id,
)
from check_model_costs import table
from release import transaction, rollback_pair
from sync import discover, schedule


def fixture():
    p = {"group": "Example", "id": 1, "template": 2, "multiplier_ppm": 1200000, "kind": "paid"}
    up = dict(id=1, enabled=True, endpoint=ORIGIN, protocol="openai_chat")
    t = dict(
        upstream_id=1,
        id=7,
        upstream_model="org/base",
        speeds=["standard"],
        enabled=True,
        payload="open_router",
    )
    r = dict(group="Example", id=2, model="org/base", enabled=True, speeds=["standard"], targets=[t])
    doc = {
        "routing": dict(
            version=8, routes=[r], upstreams=[up], groups=[dict(name="Example", enabled=True)]
        ),
        "pricing": dict(version=2, rules=[]),
    }
    ctx = dict(upstream_id=1, endpoint=ORIGIN, protocol="openai_chat", upstream_model="org/base")
    b = dict(
        official_prices=dict(group_multipliers_ppm={"Example": 1200000}, models={}),
        discoveries={
            "1": dict(models=["org/base", "org/held"], observed_at=1, pending_models=["org/held"])
        },
        channel_groups={},
        contexts=[ctx],
    )
    return [doc, b], p


def price(prompt="0.00000042", completion="0.0000012", **kwargs):
    return dict(prompt=prompt, completion=completion, **kwargs)


def provider():
    mid = "org/new"
    s = dict(
        id=mid,
        architecture=dict(input_modalities=["text", "image"], output_modalities=["text"]),
        supported_parameters=["tools"],
        pricing=price(),
        context_length=512000,
        top_provider=dict(context_length=512000, max_completion_tokens=160000),
    )
    e = dict(
        model_id=mid,
        status=0,
        pricing=price(),
        context_length=256000,
        max_completion_tokens=120000,
        max_prompt_tokens=234000,
    )
    return {"summary": s, "endpoints": [e]}


LIMITS = {"max_output_tokens": 128000, "input_token_ceiling": 1050000}


class TestQuotes(unittest.TestCase):
    def test_community_reference_is_optional_and_exact(self):
        import provider as feeds
        from unittest.mock import MagicMock
        import json
        opener = MagicMock()
        reply = opener.open.return_value.__enter__.return_value
        reply.status = 200
        reply.read.return_value = json.dumps({"openrouter": {"models": {
            "org/new": {"id": "org/new", "tool_call": False, "modalities": {"input": ["video"]}},
            "org/alias": {"id": "org/new", "tool_call": True},
        }}}).encode()
        with patch("provider.urllib.request.build_opener", return_value=opener):
            self.assertEqual(feeds.community_models(["org/new", "org/alias"]), {
                "org/new": {"tool_call": False, "input_modalities": ["video"]}
            })
            request = opener.open.call_args.args[0]
            self.assertEqual(request.full_url, "https://models.dev/api.json")
            self.assertTrue(request.get_header("User-agent").startswith("LMM-Core/"))
            self.assertFalse(request.has_header("Authorization"))
            import gzip
            reply.headers = {"Content-Encoding": "gzip"}
            reply.read.return_value = gzip.compress(reply.read.return_value)
            self.assertIn("org/new", feeds.community_models(["org/new"]))
        with patch("provider.prices", return_value={"org/new": provider()}), patch(
            "provider.community_models", side_effect=TimeoutError
        ):
            self.assertEqual(feeds.main({"quotes": ["org/new"]}), {"org/new": provider()})

    def test_public_catalog_outside_quote_batch(self):
        from provider import public_features
        from sync import observe_catalog
        state, status = {}, {}
        old = public_features([dict(provider()["summary"], id=mid) for mid in ("org/a", "org/b")])
        observe_catalog(old, state, status)
        self.assertNotIn("public_changes", status)
        observe_catalog({"org/a": old["org/a"]}, state, status)
        self.assertEqual(status["public_catalog"], "incomplete")
        self.assertEqual(state["public_features"], old)
        new = deepcopy(old)
        new["org/c"] = new.pop("org/b")
        new["org/a"]["input"].append("video")
        observe_catalog(new, state, status)
        event = status["public_changes"]
        self.assertEqual(event["new"], ["org/c"])
        self.assertEqual(event["missing"], ["org/b"])
        self.assertEqual(event["changed"]["org/a"]["input"]["added"], ["video"])
        status = {}
        observe_catalog(new, state, status)
        self.assertNotIn("public_changes", status)
        self.assertEqual(state["last_public_change"]["new"], ["org/c"])
        self.assertNotIn("owned", state)

    def test_native_tool_observations_are_non_authoritative(self):
        from sync import observe_features
        state, status, q = {}, {}, provider()
        q["endpoints"][0]["native_tools"] = {"vendor:search": {"type": "search"}}
        observe_features("org/new", q, state, status)
        self.assertEqual(status["feature_changes"]["org/new"]["native_tools"]["added"], ["vendor:search"])
        status = {}
        observe_features("org/new", q, state, status)
        self.assertFalse(status)
        q["endpoints"][0]["native_tools"] = {}
        observe_features("org/new", q, state, status)
        self.assertEqual(status["feature_changes"]["org/new"]["native_tools"]["removed"], ["vendor:search"])
        self.assertNotIn("owned", state)

    def test_video_surcharge_requires_review(self):
        q = provider()
        q["summary"]["architecture"]["input_modalities"].append("video")
        q["endpoints"][0]["pricing"]["video"] = "0.00001"
        with self.assertRaises(Hold):
            quote("org/new", **q, limits=LIMITS)

    def test_identity(self):
        for mid in (
            "a/../b",
            "provider/m:batch",
            "warm/fast",
            "~internal/x",
            "small/test:free",
            "a/b?token=1",
            "openrouter/auto",
            "abc/latest-latest",
            "a/../x",
            "/foo",
            "a/%2f",
        ):
            self.assertIsNone(source_id("paid", mid))
        self.assertEqual(source_id("paid", "a/v1:tee"), "a/v1:tee")
        self.assertEqual(source_id("gpt", "gpt-6.3-astra"), "openai/gpt-6.3-astra")
        self.assertIsNone(source_id("gpt", "claude-foo"))

    def test_regular_ceiling_and_limits(self):
        q = provider()
        first = q["endpoints"][0]
        first["pricing"] = price(discount="0.5")
        q["endpoints"].append({**first, "pricing": price(completion="0.000004")})
        for extra in (dict(service_tier="priority"), dict(status=2)):
            q["endpoints"].append({**first, **extra, "pricing": price("0.9")})
        tariff, context = quote("org/new", **q, limits=LIMITS)
        self.assertEqual(tariff["rates"]["input"], 840000)
        self.assertEqual(tariff["rates"]["output"], 4000000)
        self.assertEqual(context["max_input_tokens"], 234000)
        self.assertEqual(context["max_output_tokens"], 120000)
        self.assertTrue(context["metadata"]["tool_call"])
        self.assertEqual(rate_rows(price("0.0000000000001"), False)[0]["input"], 1)

    def test_meters_and_free_boundary(self):
        for v in [
            price("NaN"),
            price("-1"),
            price("1e999999"),
            price(discount="1"),
            price(image_output="0.01"),
            price(request="0.01"),
            price(new_fee="0.45"),
            price(internal_reasoning="0.1"),
            price("0", "0"),
        ]:
            with self.subTest(v=v), self.assertRaises(Hold):
                rate_rows(v, False)
        self.assertFalse(any(rate_rows(price("0", "0"), True)[0].values()))
        for v in [
            price("0", "0", web_search="0.1"),
            price("0", "0", input_cache_read="0.000001"),
            price(),
        ]:
            with self.assertRaises(Hold):
                rate_rows(v, True)

    def test_tiers(self):
        q = provider()
        q["endpoints"][0]["pricing"]["overrides"] = [dict(min_prompt_tokens=272000, prompt="0.000004")]
        price1, _ = quote("org/new", **q, limits=LIMITS)
        self.assertEqual(list(table(price1)), [0, 272001])
        self.assertEqual(table(price1)[272001]["input"], 4)
        weekend = price(overrides=[dict(utc_days=["sunday"], prompt="0.000001")])
        self.assertEqual(rate_rows(weekend, False)[0]["input"], 1_000_000)

    def test_ineligible(self):
        for key, value in {"model_id": "another/model", "status": 1, "context_length": 0}.items():
            q = provider()
            q["endpoints"][0][key] = value
            with self.assertRaises(Hold):
                quote("org/new", **q, limits=LIMITS)
        q = provider()
        q["summary"]["architecture"]["output_modalities"] = ["text", "image"]
        with self.assertRaises(Hold):
            quote("org/new", **q, limits=LIMITS)


class TestReconcile(unittest.TestCase):
    def setUp(self):
        self.pair, self.p = fixture()
        self.cfg = dict(channel=[self.p], max_changes=4, max_quotes=5)
        self.state = bootstrap(self.pair, [self.p])
        self.obs = {1: dict(models=["org/new", "org/held", "org/base"], observed_at=20)}

    def test_do_not_reopen(self):
        self.pair[1]["discoveries"]["1"]["models"].append("org/new")
        rows = candidates(self.pair, [self.p], self.state, self.obs)
        self.assertEqual([m for _, m, _, _ in rows], ["org/new"])
        self.pair[1]["discoveries"]["1"]["pending_models"].append("org/new")
        self.assertEqual(candidates(self.pair, [self.p], self.state, self.obs), [])
        self.pair[1]["discoveries"]["1"]["pending_models"].remove("org/new")
        self.assertEqual(candidates(self.pair, [self.p], self.state, self.obs), [])

    def test_operator_changes(self):
        for field, value in (
            ("enabled", False),
            ("protocol", "other"),
            ("endpoint", "https://example.org"),
        ):
            pair = deepcopy(self.pair)
            pair[0]["routing"]["upstreams"][0][field] = value
            with self.assertRaises(Hold):
                channel(pair, self.p)
        self.pair[0]["routing"]["routes"][0]["targets"][0]["enabled"] = False
        with self.assertRaises(Hold):
            channel(self.pair, self.p)

    def test_new_model_and_idempotence(self):
        before = deepcopy(self.pair)
        with patch("sync.fetch", side_effect=[{"1": self.obs[1]}, {"org/new": provider()}]):
            obs, items = discover(
                self.pair, self.cfg, "unused", LIMITS, self.state, dict(channels={}, held=[])
            )
        req = proposal(self.pair, items, obs, 30)
        self.assertEqual(self.pair, before)
        self.assertEqual(req["routing"]["routes"][-1]["targets"][0]["id"], 8)
        after = [dict(routing=req["routing"], pricing=req["prices"]), req["bindings"]]
        record_success(self.state, before, after, items)
        with patch("sync.fetch", side_effect=[{"1": self.obs[1]}, {"org/new": provider()}]):
            _, second = discover(
                after, self.cfg, "unused", LIMITS, self.state, dict(channels={}, held=[])
            )
        self.assertEqual(second, [])
        after[1]["official_prices"]["models"]["org/new"]["source"] = "operator"
        self.assertEqual(candidates(after, [self.p], self.state, self.obs), [])
        self.assertFalse(self.state["owned"])
        self.assertIn("ROLLBACK;", transaction(before, after))
        self.assertIn("COMMIT;", transaction(after, rollback_pair(before), True))
        with self.assertRaises(Hold):
            transaction(before, before)
        with self.assertRaises(Hold):
            proposal(before, items, obs, 700)

    def test_same_price_capability_drift(self):
        q = provider()
        tariff, limits = quote("org/new", **q, limits=LIMITS)
        item = choose(self.pair, self.state, self.p, "org/new", False, tariff, limits, table)
        req = proposal(self.pair, [item], self.obs, 30)
        after = [dict(routing=req["routing"], pricing=req["prices"]), req["bindings"]]
        record_success(self.state, self.pair, after, [item])
        q["summary"]["architecture"]["input_modalities"].append("video")
        q["summary"]["supported_parameters"] = ["reasoning"]
        q["community"] = {"tool_call": True}
        status = dict(channels={}, held=[])
        after[0]["pricing"]["rules"].append(dict(model="org/new", group="Example"))
        self.state["owned"]["org/new"] = ownership(after, "org/new")
        with patch("sync.fetch", side_effect=[{"1": self.obs[1]}, {"org/new": q}]):
            obs, changes = discover(after, self.cfg, "unused", LIMITS, self.state, status)
        self.assertEqual(status["capability_drift"], [["org/new", ["tool_call"]]])
        updated = proposal(after, changes, obs, 30)
        meta = updated["bindings"]["contexts"][-1]["metadata"]
        self.assertEqual(meta["input_modalities"], ["text", "image", "video"])
        self.assertTrue(meta["reasoning"])
        self.assertFalse(meta["tool_call"])
        self.assertEqual(updated["bindings"]["official_prices"], after[1]["official_prices"])
        self.assertEqual(updated["routing"]["routes"], after[0]["routing"]["routes"])
        from release import check_diff
        target = [dict(routing=updated["routing"], pricing=updated["prices"]), updated["bindings"]]
        target[1]["contexts"][-1]["max_input_tokens"] += 1
        with self.assertRaisesRegex(Hold, "unexpected_context"):
            check_diff(after, updated, target, changes)
        target[1]["contexts"][-1]["max_input_tokens"] -= 1
        record_success(self.state, after, target, changes)
        with patch("sync.fetch", side_effect=[{"1": self.obs[1]}, {"org/new": q}]):
            _, repeated = discover(target, self.cfg, "unused", LIMITS, self.state, dict(channels={}, held=[]))
        self.assertEqual(repeated, [])
        q["endpoints"][0].update(input_modalities=["text"], supported_parameters=[])
        _, narrow = quote("org/new", q["summary"], q["endpoints"], LIMITS)
        self.assertEqual(narrow["metadata"]["input_modalities"], ["text"])
        self.assertFalse(narrow["metadata"]["reasoning"])

    def test_manual_tariff_and_spikes(self):
        tariff, limits = quote("org/new", **provider(), limits=LIMITS)
        self.pair[1]["official_prices"]["models"]["org/new"] = deepcopy(tariff)
        self.state["owned"]["org/new"] = ownership(self.pair, "org/new")
        tariff["rates"]["input"] *= 3
        for refresh in (False, True):
            with self.assertRaises(Hold):
                choose(self.pair, self.state, self.p, "org/new", refresh, tariff, limits, table)

    def test_missing_or_bad_feed(self):
        with patch("sync.fetch", return_value={"1": None}), self.assertRaises(Hold):
            discover(self.pair, self.cfg, "unused", LIMITS, self.state, dict(channels={}, held=[]))
        status = dict(channels={}, held=[])
        with patch("sync.fetch", side_effect=[{"1": self.obs[1]}, {}]):
            _, items = discover(self.pair, self.cfg, "unused", LIMITS, self.state, status)
        self.assertFalse(items)
        self.assertEqual(status["held"][0][-1], "quote_unavailable")
        self.assertEqual(len(candidates(self.pair, [self.p], self.state, self.obs)), 1)

    def test_round_robin(self):
        raw = [(self.p, str(i), str(i), True) for i in range(7)]
        seen = set()
        for _ in range(3):
            seen.update(v[2] for v in schedule(raw, self.state, 3))
        self.assertEqual(len(seen), 7)
