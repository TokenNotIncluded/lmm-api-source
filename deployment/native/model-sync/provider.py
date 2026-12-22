"""Read-only provider requests, run under the existing service identity."""

import concurrent.futures
import json
import sys
import re
import time
import tomllib
import urllib.request
from pathlib import Path

from catalog import ORIGIN, require, source_id

MAX_RESPONSE = 8 * 1024 * 1024


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def get(path, origin=ORIGIN, token=None):
    # Public pricing is always fetched from OpenRouter. Authenticated origins
    # must match both the operator policy and Core's original credential binding.
    if token:
        require(
            path == "/models" and re.fullmatch(r"https://[a-z0-9.-]+/(?:api/)?v1", origin),
            "unapproved_origin",
        )
    else:
        require(origin == ORIGIN, "unapproved_origin")
    headers = {"User-Agent": "LMM-Core/ModelCatalog", "Accept": "application/json"}
    if token:
        headers["Authorization"] = "Bearer " + token
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    with opener.open(urllib.request.Request(origin + path, headers=headers), timeout=12) as r:
        require(r.status == 200, "http_error")
        raw = r.read(MAX_RESPONSE + 1)
    require(len(raw) <= MAX_RESPONSE, "oversize_catalog")
    response = json.loads(raw, parse_float=str)
    require(
        not response.get("has_more") and not response.get("next") and not response.get("error"),
        "partial_catalog",
    )
    return response["data"]


def inventory(upstream, cfg):
    cid = upstream["id"]
    require(
        upstream["enabled"]
        and any(
            u["id"] == cid
            and u["endpoint"] == upstream["endpoint"]
            and u["credential"] == upstream["credential"]
            for u in cfg["routing"]["upstreams"]
        ),
        "binding_change",
    )
    bindings = [c for c in cfg["credentials"] if c["reference"] == upstream["credential"]]
    require(len(bindings) == 1, "missing_binding")
    token = Path(bindings[0]["secret_file"]).read_text().strip()
    require(token and "\n" not in token, "invalid_binding")
    result = get("/models", upstream["endpoint"], token)
    require(isinstance(result, list) and 0 < len(result) <= 10000, "bad_catalog")
    models = set()
    for row in result:
        mid = row["id"]
        require(
            isinstance(mid, str)
            and 0 < len(mid) <= 256
            and mid.isprintable()
            and mid.strip() == mid
            and token not in mid,
            "invalid_catalog",
        )
        models.add(mid)
    return {"models": sorted(models), "observed_at": int(time.time())}


def community_models(ids):
    # This endpoint is public. Never send channel identifiers, credentials or model lists.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    request = urllib.request.Request(
        "https://models.dev/api.json",
        headers={"User-Agent": "LMM-Core/ModelCatalog (+https://api.lmm.best)",
                 "Accept": "application/json", "Accept-Encoding": "gzip"},
    )
    with opener.open(request, timeout=6) as reply:
        require(reply.status == 200, "community_http")
        raw = reply.read(24 * 1024 * 1024 + 1)
        if reply.headers.get("Content-Encoding") == "gzip":
            import gzip
            import io
            with gzip.GzipFile(fileobj=io.BytesIO(raw)) as stream:
                raw = stream.read(24 * 1024 * 1024 + 1)
    require(len(raw) <= 24 * 1024 * 1024, "community_oversize")
    models = json.loads(raw)["openrouter"]["models"]
    result = {}
    for mid in ids:
        row = models.get(mid)
        if not isinstance(row, dict) or row.get("id") != mid:
            continue
        result[mid] = {k: row[k] for k in ("reasoning", "tool_call") if type(row.get(k)) is bool}
        modalities = row.get("modalities")
        if isinstance(modalities, dict) and isinstance(modalities.get("input"), list):
            result[mid]["input_modalities"] = [
                m for m in ("text", "image", "video") if m in modalities["input"]
            ]
    return result


def public_features(catalog):
    # Retain bounded declarations only. Never promote this snapshot to a quote.
    def fields(values):
        if not isinstance(values, list) or len(values) > 128:
            return []
        return sorted({v for v in values if isinstance(v, str) and 0 < len(v) <= 96
                       and v.isascii() and v.isprintable()})

    rows = {}
    for model in catalog:
        mid = model.get("id")
        arch = model.get("architecture")
        if not (isinstance(mid, str) and 0 < len(mid) <= 160 and mid.isascii()
                and mid.isprintable() and isinstance(arch, dict)):
            continue
        rows[mid] = dict(input=fields(arch.get("input_modalities")),
                         output=fields(arch.get("output_modalities")),
                         parameters=fields(model.get("supported_parameters")),
                         endpoints=fields(model.get("endpoints")))
    return rows


def prices(ids, watch=False):
    found = {}
    catalog = get("/models")
    require(isinstance(catalog, list) and 0 < len(catalog) <= 10000, "bad_catalog")
    for m in catalog:
        if m["id"] in ids:
            require(m["id"] not in found, "duplicate_model")
            found[m["id"]] = m

    def endpoint(mid):
        try:
            require(
                source_id("free" if mid.endswith(":free") else "paid", mid) == mid,
                "bad_id",
            )
            data = get("/models/" + mid + "/endpoints")
            require(data.get("id", mid) == mid, "mismatched_model")
            return {"summary": found[mid], "endpoints": data["endpoints"]}
        except Exception:
            return None

    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        result = dict(zip(found, pool.map(endpoint, found)))
    if watch:
        result["_public"] = public_features(catalog)
    return result


def main(request):
    if request == {"inventory": True}:
        return get("/models")
    if "quotes" in request:
        watch = request.get("watch") is True
        result = prices(set(request["quotes"]), watch)
        public = result.get("_public", {})
        try:
            community = community_models(public or result)
        except Exception:
            community = None
        if watch:
            result["_community"] = None if community is None else len(community)
        for mid, metadata in (community or {}).items():
            if mid in result and mid not in ("_public", "_community") and result[mid]:
                result[mid]["community"] = metadata
        return result
    cfg = tomllib.loads(Path(request["model_file"]).read_text())

    def observe(u):
        try:
            return inventory(u, cfg)
        except Exception:
            return None

    upstreams = request["channels"]
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        return dict(zip([u["id"] for u in upstreams], pool.map(observe, upstreams)))


if __name__ == "__main__":
    try:
        json.dump(main(json.load(sys.stdin)), sys.stdout)
    except Exception:
        sys.exit(1)
