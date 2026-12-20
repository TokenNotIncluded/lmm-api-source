#!/usr/bin/env python3
"""Bounded real HTTP protocol matrix. No account creation, retries or secrets in reports."""
import argparse
import base64
import http.client
import json
import os
import re
import secrets
import struct
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zlib

PROTOCOLS = ("chat", "responses", "anthropic", "gemini")
MAX_BODY = 2 * 1024 * 1024
FIELD = re.compile(r"^[A-Za-z0-9_.\[\]-]{1,120}$")
FIELD_HINT = re.compile(r"""(?:unknown|unsupported|unrecognized|unexpected|missing|required|invalid)\s+(?:request\s+)?(?:field|parameter|property|argument|key)\s*[:=]?\s*['"`]?([A-Za-z_][A-Za-z0-9_.\[\]-]{0,119})""", re.I)

# Provider strings in public CI artifacts can themselves be credentials or
# prompts. Preserve fixed diagnostic vocabulary; never retain arbitrary codes
# or user-supplied field path segments.
SAFE_FIELDS = frozenset((
    "model", "messages", "input", "contents", "content", "role", "id",
    "call_id", "tool_call_id", "tool_use_id", "originator", "client_metadata",
    "metadata", "max_tokens", "max_completion_tokens", "max_output_tokens",
    "maxOutputTokens", "reasoning", "reasoning_effort", "thinking",
    "thinkingConfig", "tools", "tool_choice", "toolConfig", "function_call_output",
    "previous_response_id", "instructions", "system", "temperature", "top_p",
    "top_k", "stop", "stop_sequences", "generationConfig", "stream",
    "stream_options", "response_format", "service_tier", "store", "text",
    "include", "parallel_tool_calls", "parts", "type", "arguments",
    "usage", "input_tokens", "output_tokens", "cache_creation_input_tokens",
    "cache_write_tokens", "prompt_tokens", "completion_tokens",
))
SAFE_CODES = frozenset((
    "invalid_request", "invalid_request_error", "missing_required_parameter",
    "missing_parameter", "missing_field", "unknown_parameter", "unknown_field",
    "unrecognized_parameter", "unsupported_parameter", "unsupported_field",
    "unsupported_value", "invalid_parameter", "invalid_type", "invalid_value",
    "conflicting_parameters", "duplicate_parameter", "authentication_error",
    "permission_error", "permission_denied", "unauthorized", "forbidden",
    "not_found", "not_found_error", "model_not_found", "rate_limit_error",
    "rate_limit_exceeded", "insufficient_quota", "overloaded_error",
    "api_error", "server_error", "upstream_error", "upstream_stream_failed",
    "invalid_upstream_response", "settlement_pending", "relay_timeout",
    "request_cancelled", "INVALID_ARGUMENT", "UNAUTHENTICATED",
    "PERMISSION_DENIED", "RESOURCE_EXHAUSTED", "NOT_FOUND", "UNAVAILABLE",
    "INTERNAL", "DEADLINE_EXCEEDED", "FAILED_PRECONDITION",
))


def field_label(value):
    if not isinstance(value, str) or not FIELD.fullmatch(value):
        return None
    root = re.split(r"[.\[]", value, maxsplit=1)[0]
    return root if root in SAFE_FIELDS else "unrecognized"


class MatrixError(Exception):
    def __init__(self, kind, **detail):
        self.kind, self.detail = kind, detail
        super().__init__(kind)


def error_details(obj):
    err = obj.get("error", obj) if isinstance(obj, dict) else {}
    if not isinstance(err, dict):
        return {}
    result = {}
    for key in ("code", "type", "param", "status"):
        value = err.get(key)
        # Provider status is not the matrix outcome ("pass"/"fail").
        label = "provider_status" if key == "status" else key
        if isinstance(value, str) and FIELD.fullmatch(value):
            result[label] = field_label(value) if key == "param" else (value if value in SAFE_CODES else "unrecognized")
        elif isinstance(value, int) and not isinstance(value, bool):
            result[label] = value
    # Only extract structured field names, never descriptions or values.
    if "param" not in result:
        details = err.get("details")
        if isinstance(details, list):
            for detail in details[:8]:
                if not isinstance(detail, dict):
                    continue
                violations = detail.get("fieldViolations")
                if not isinstance(violations, list):
                    continue
                for violation in violations[:8]:
                    field = violation.get("field") if isinstance(violation, dict) else None
                    if isinstance(field, str) and FIELD.fullmatch(field):
                        result["param"] = field_label(field)
                        break
                if "param" in result:
                    break
    msg = err.get("message")
    if isinstance(msg, str):
        match = FIELD_HINT.search(msg)
        if match:
            result["field_hint"] = field_label(match[1])
        else:
            for term in ("unknown", "unsupported", "missing", "invalid", "required", "duplicate", "timeout", "rate limit", "quota", "overload"):
                if term in msg.lower():
                    result["message_class"] = term
                    break
    return result


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def parse_sse(lines):
    event, data = None, []
    for raw in lines:
        line = raw.decode("utf-8", errors="strict").rstrip("\r\n")
        if not line:
            if data:
                payload = "\n".join(data)
                yield event, "[DONE]" if payload == "[DONE]" else json.loads(payload)
            event, data = None, []
        elif line.startswith(":"):
            continue
        else:
            field, _, value = line.partition(":")
            value = value.removeprefix(" ")
            if field == "event":
                event = value
            elif field == "data":
                data.append(value)
    if data:
        raise MatrixError("sse_incomplete_frame")


def usage_evidence(protocol, raw):
    """Check wire counters (not the supplier tariff or ledger)."""
    invalid, inconsistent = [], []
    if raw is not None and not isinstance(raw, dict):
        invalid.append("usage")
    raw = raw if isinstance(raw, dict) else {}
    names = {"chat": ("prompt_tokens", "completion_tokens"),
             "responses": ("input_tokens", "output_tokens"),
             "anthropic": ("input_tokens", "output_tokens"),
             "gemini": ("promptTokenCount", "candidatesTokenCount")}[protocol]
    maximum = (1 << 64) - 1

    def counter(obj, key, prefix=""):
        if obj is None:
            return None
        if not isinstance(obj, dict):
            if prefix and prefix not in invalid:
                invalid.append(prefix)
            return None
        value = obj.get(key)
        if value is None:
            return None
        if type(value) is int and 0 <= value <= maximum:
            return value
        invalid.append(prefix + "." + key if prefix else key)
        return None

    input_count, output_count = (counter(raw, name) for name in names)
    cache_write = []
    if protocol in ("chat", "responses"):
        input_key, output_key = (("prompt_tokens_details", "completion_tokens_details") if protocol == "chat"
                                 else ("input_tokens_details", "output_tokens_details"))
        details = raw.get(input_key)
        cached = counter(details, "cached_tokens", input_key)
        reasoning = counter(raw.get(output_key), "reasoning_tokens", output_key)
        canonical_write = counter(raw, "cache_creation_input_tokens")
        aliases = [counter(details, name, input_key) for name in
                   ("cached_creation_tokens", "cache_write_tokens", "cache_creation_input_tokens")]
        alias_max = max((v for v in aliases if v is not None), default=None)
        if canonical_write is not None and alias_max is not None and canonical_write != alias_max:
            inconsistent.append("cache_write_alias_mismatch")
        cache_write = [canonical_write, *aliases]
        if protocol == "chat":
            hit = counter(raw, "prompt_cache_hit_tokens")
            missed = counter(raw, "prompt_cache_miss_tokens")
            if cached is not None and hit is not None and cached != hit:
                inconsistent.append("cache_read_alias_mismatch")
            if cached is None:
                cached = hit
            if missed is not None and input_count is not None:
                if missed > input_count or (cached is not None and cached + missed != input_count):
                    inconsistent.append("cache_partition_mismatch")
        if input_count is not None and cached is not None and cached > input_count:
            inconsistent.append("cache_read_above_input")
        if output_count is not None and reasoning is not None and reasoning > output_count:
            inconsistent.append("reasoning_above_output")
        total = counter(raw, "total_tokens")
        if total is not None and input_count is not None and output_count is not None and total != input_count + output_count:
            inconsistent.append("usage_total_mismatch")
    elif protocol == "anthropic":
        # Anthropic reports disjoint uncached input, cache read and cache write.
        # Do not compare either cache counter to uncached input.
        counter(raw, "cache_read_input_tokens")
        cache_write = [counter(raw, "cache_creation_input_tokens")]
        thinking = counter(raw.get("output_tokens_details"), "thinking_tokens", "output_tokens_details")
        if thinking is not None and output_count is not None and thinking > output_count:
            inconsistent.append("reasoning_above_output")
    else:
        thoughts = counter(raw, "thoughtsTokenCount")
        cached = counter(raw, "cachedContentTokenCount")
        tool_prompt = counter(raw, "toolUsePromptTokenCount")
        total = counter(raw, "totalTokenCount")
        if output_count is not None:
            output_count += thoughts or 0
            if output_count > maximum:
                inconsistent.append("usage_overflow")
        if input_count is not None and cached is not None and cached > input_count:
            inconsistent.append("cache_read_above_input")
        if total is not None and input_count is not None and output_count is not None:
            known = input_count + output_count + (tool_prompt or 0)
            if known > total or (tool_prompt is not None and known != total):
                inconsistent.append("usage_total_mismatch")
    return {"usage_input_tokens":input_count,"usage_output_tokens":output_count,
            "usage_missing":[name for name,value in zip(names,(input_count,output_count)) if value is None],
            "usage_invalid":invalid, "usage_inconsistent":inconsistent,
            "cache_write_present":any(value is not None for value in cache_write)}


def ensure_usage(detail, target):
    if detail.get("usage_invalid"):
        raise MatrixError("invalid_usage_fields", **detail)
    if detail.get("usage_missing"):
        raise MatrixError("missing_usage_fields", **detail)
    if detail.get("usage_inconsistent"):
        raise MatrixError("inconsistent_usage", **detail)
    if target.get("cache_write") and not detail.get("cache_write_present"):
        raise MatrixError("cache_write_aggregate_missing", **detail)
    if detail.get("usage_output_tokens", 0) > target.get("tokens", 128):
        raise MatrixError("output_tokens_above_requested_bound", **detail)


def stream_answer(protocol, frames):
    text, terminal, usage, stopped, frame_count = [], False, False, False, 0
    counters = {}
    for event, obj in frames:
        frame_count += 1
        if terminal:
            raise MatrixError("sse_after_terminal")
        if obj == "[DONE]":
            if protocol != "chat" or not stopped:
                raise MatrixError("sse_unexpected_done")
            terminal = True
            continue
        if not isinstance(obj, dict):
            raise MatrixError("sse_invalid_object")
        typ = obj.get("type", event)
        if obj.get("error") is not None or typ in ("error", "response.failed", "response.incomplete"):
            raise MatrixError("sse_provider_error", **error_details(obj.get("response", obj)))
        # Anthropic splits input usage and terminal output usage across events.
        candidates = (obj.get("usage"), obj.get("usageMetadata"),
                      obj.get("message",{}).get("usage") if isinstance(obj.get("message"),dict) else None,
                      obj.get("response",{}).get("usage") if isinstance(obj.get("response"),dict) else None)
        for candidate in candidates:
            if isinstance(candidate, dict):
                counters.update(candidate)
        if protocol == "chat":
            for choice in obj.get("choices", []):
                delta = choice.get("delta", {}).get("content")
                if isinstance(delta, str):
                    text.append(delta)
                reason = choice.get("finish_reason")
                if reason is not None:
                    if reason != "stop":
                        raise MatrixError("sse_non_success_finish", frames=frame_count)
                    stopped = True
            usage |= isinstance(obj.get("usage"), dict)
        elif protocol == "responses":
            if typ == "response.output_text.delta":
                text.append(obj.get("delta", ""))
            if typ == "response.completed":
                if obj.get("response", {}).get("status") != "completed":
                    raise MatrixError("sse_non_success_finish", frames=frame_count)
                terminal = True
                usage |= isinstance(obj.get("response", {}).get("usage"), dict)
        elif protocol == "anthropic":
            if typ == "content_block_delta":
                text.append(obj.get("delta", {}).get("text", ""))
            if typ == "message_delta":
                reason = obj.get("delta", {}).get("stop_reason")
                if reason is not None:
                    if reason not in ("end_turn", "stop_sequence"):
                        raise MatrixError("sse_non_success_finish", frames=frame_count)
                    stopped = True
            if typ == "message_stop":
                if not stopped:
                    raise MatrixError("sse_missing_finish_reason", frames=frame_count)
                terminal = True
            usage |= isinstance(obj.get("usage"), dict) or isinstance(obj.get("message", {}).get("usage"), dict)
        else:
            for candidate in obj.get("candidates", []):
                for part in candidate.get("content", {}).get("parts", []):
                    if not part.get("thought"):
                        text.append(part.get("text", ""))
                reason = candidate.get("finishReason")
                if reason is not None:
                    if reason != "STOP":
                        raise MatrixError("sse_non_success_finish", frames=frame_count)
                    stopped = True
            usage |= isinstance(obj.get("usageMetadata"), dict)
    if protocol == "gemini":
        terminal = stopped  # Gemini has no separate sentinel.
    if not terminal:
        raise MatrixError("sse_missing_terminal", frames=frame_count)
    if not all(isinstance(part, str) for part in text):
        raise MatrixError("sse_invalid_text_delta")
    if not "".join(text).strip():
        raise MatrixError("sse_empty_text", frames=frame_count)
    if not usage:
        raise MatrixError("sse_missing_usage", frames=frame_count, terminal=True)
    return "".join(text), {"frames": frame_count, "usage_present": usage, "terminal": True} | usage_evidence(protocol,counters)


def valid_base(base):
    parsed = urllib.parse.urlsplit(base)
    if parsed.username or parsed.password or parsed.query or parsed.fragment or parsed.path not in ("", "/"):
        raise ValueError("base must be an origin, without credentials, path or query")
    if parsed.scheme == "https" and parsed.hostname:
        return base.rstrip("/")
    if parsed.scheme == "http" and parsed.hostname in ("localhost", "127.0.0.1", "::1"):
        return base.rstrip("/")
    raise ValueError("use HTTPS or a loopback HTTP test server")


class Client:
    def __init__(self, base, key, limit, timeout):
        self.base, self.key = valid_base(base), key
        self.limit, self.timeout, self.count = limit, timeout, 0
        self.opener = urllib.request.build_opener(NoRedirect)

    def exchange(self, protocol, model, payload=None, stream=False):
        if self.count >= self.limit:
            raise MatrixError("request_budget_exhausted")
        self.count += 1
        headers = {"Accept": "text/event-stream" if stream else "application/json",
                   "Content-Type": "application/json", "User-Agent": "lmm-live-matrix/1"}
        if payload is None:
            path = "/v1/models"
            headers["Authorization"] = "Bearer " + self.key
        elif protocol == "gemini":
            path = "/v1beta/models/" + urllib.parse.quote(model, safe="") + (":streamGenerateContent?alt=sse" if stream else ":generateContent")
            headers["x-goog-api-key"] = self.key
        elif protocol == "anthropic":
            path = "/v1/messages"
            headers.update({"x-api-key": self.key, "anthropic-version": "2023-06-01"})
        else:
            path = "/v1/chat/completions" if protocol == "chat" else "/v1/responses"
            headers["Authorization"] = "Bearer " + self.key
        body = None if payload is None else json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(self.base + path, data=body, headers=headers)
        start = time.monotonic()
        detail = {}
        try:
            with self.opener.open(req, timeout=self.timeout) as response:
                request_id = response.headers.get("x-request-id", "")
                detail = {"http": response.status}
                if FIELD.fullmatch(request_id):
                    detail["request_id"] = request_id
                def lines():
                    size = 0
                    while True:
                        if time.monotonic() - start > self.timeout:
                            raise MatrixError("deadline", **detail)
                        line = response.readline(MAX_BODY + 1 - size)
                        if not line:
                            if response.length is not None and response.length != 0:
                                raise MatrixError("truncated_http_body", **detail)
                            break
                        size += len(line)
                        if size > MAX_BODY:
                            raise MatrixError("body_limit", **detail)
                        yield line
                if stream:
                    if response.headers.get_content_type() != "text/event-stream":
                        raise MatrixError("wrong_stream_content_type", **detail)
                    answer, info = stream_answer(protocol, parse_sse(lines()))
                    return answer, detail | info
                raw = b"".join(lines())
                data = json.loads(raw)
                if not isinstance(data, dict):
                    raise MatrixError("invalid_json_object", **detail)
                if data.get("error") is not None:
                    raise MatrixError("http_success_error_object", **detail, **error_details(data))
                return data, detail
        except urllib.error.HTTPError as exc:
            try:
                info = error_details(json.loads(exc.read(16384)))
            except (ValueError, OSError, http.client.HTTPException):
                info = {}
            finally:
                exc.close()
            rid = exc.headers.get("x-request-id", "")
            if FIELD.fullmatch(rid):
                info["request_id"] = rid
            raise MatrixError("http_error", http=exc.code, **info) from None
        except MatrixError as err:
            err.detail = detail | err.detail
            raise
        except http.client.IncompleteRead:
            raise MatrixError("truncated_http_body", **detail) from None
        except (TimeoutError, urllib.error.URLError, OSError, http.client.HTTPException):
            raise MatrixError("transport_error", **detail) from None
        except (ValueError, UnicodeError, TypeError, KeyError, AttributeError):
            raise MatrixError("malformed_response", **detail) from None


def payload(protocol, model, messages, tokens, stream=False):
    if protocol == "chat":
        return {"model": model, "messages": messages, "max_completion_tokens": tokens, "stream": stream}
    if protocol == "responses":
        return {"model": model, "input": messages, "max_output_tokens": tokens, "store": False, "stream": stream}
    if protocol == "anthropic":
        return {"model": model, "messages": messages, "max_tokens": tokens, "stream": stream}
    return {"contents": messages, "generationConfig": {"maxOutputTokens": tokens}}


def user(protocol, text):
    return {"role": "user", "parts": [{"text": text}]} if protocol == "gemini" else {"role": "user", "content": text}


def read_answer(protocol, response):
    try:
        if protocol == "chat":
            item = response["choices"][0]["message"]
            text = item.get("content") or ""
            return text, item, isinstance(response.get("usage"), dict)
        if protocol == "responses":
            items = response["output"]
            text = "".join(p.get("text", "") for i in items if i.get("type") == "message" for p in i.get("content", []) if p.get("type") == "output_text")
            return text, items, isinstance(response.get("usage"), dict)
        if protocol == "anthropic":
            blocks = response["content"]
            return "".join(p.get("text", "") for p in blocks if p.get("type") == "text"), {"role": "assistant", "content": blocks}, isinstance(response.get("usage"), dict)
        item = response["candidates"][0]["content"]
        return "".join(p.get("text", "") for p in item["parts"] if not p.get("thought")), item, isinstance(response.get("usageMetadata"), dict)
    except (KeyError, IndexError, TypeError, AttributeError):
        raise MatrixError("missing_response_fields") from None


def ensure_finished(protocol, response, detail, *, tool=False):
    """A text marker in an incomplete or filtered response is not a pass."""
    try:
        if protocol == "chat":
            reason = response["choices"][0].get("finish_reason")
            expected = ("tool_calls", "function_call") if tool else ("stop",)
        elif protocol == "responses":
            reason = response.get("status")
            expected = ("completed",)
        elif protocol == "anthropic":
            reason = response.get("stop_reason")
            expected = ("tool_use",) if tool else ("end_turn", "stop_sequence")
        else:
            reason = response["candidates"][0].get("finishReason")
            expected = ("STOP",)
    except (KeyError, IndexError, TypeError, AttributeError):
        raise MatrixError("missing_finish_reason", **detail) from None
    if reason is None:
        raise MatrixError("missing_finish_reason", **detail)
    if reason not in expected:
        safe = reason if reason in ("length","max_tokens","content_filter","refusal","incomplete","failed","cancelled","in_progress","queued","MAX_TOKENS","SAFETY","RECITATION","BLOCKLIST","PROHIBITED_CONTENT","SPII","IMAGE_SAFETY","CONTINUATION","STOP","stop","end_turn","stop_sequence","tool_calls","tool_use","function_call","completed") else "unrecognized"
        raise MatrixError("non_success_finish", finish_reason=safe, **detail)


def image_message(protocol, color):
    # Generated 32x32 RGB fixture: no external fetch or repository binary.
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    rgb = {"RED":b"\xff\x00\x00", "GREEN":b"\x00\xff\x00", "BLUE":b"\x00\x00\xff"}[color]
    pixels = (b"\x00" + rgb * 32) * 32
    png = (b"\x89PNG\r\n\x1a\n"
           + chunk(b"IHDR", struct.pack(">IIBBBBB", 32, 32, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
    encoded = base64.b64encode(png).decode("ascii")
    prompt = "Look at the image. Is its color RED, GREEN or BLUE? Reply with just the color word."
    url = "data:image/png;base64," + encoded
    if protocol == "chat":
        return {"role":"user","content":[{"type":"text","text":prompt},{"type":"image_url","image_url":{"url":url}}]}
    if protocol == "responses":
        return {"role":"user","content":[{"type":"input_text","text":prompt},{"type":"input_image","image_url":url}]}
    if protocol == "anthropic":
        return {"role":"user","content":[{"type":"text","text":prompt},{"type":"image","source":{"type":"base64","media_type":"image/png","data":encoded}}]}
    return {"role":"user","parts":[{"text":prompt},{"inlineData":{"mimeType":"image/png","data":encoded}}]}


def tools_payload(protocol, p):
    schema = {"type": "object", "properties": {"value": {"type": "string"}}, "required": ["value"]}
    name = "matrix_echo"
    fn = {"name": name, "description": "Return the provided test value.", "parameters": schema}
    if protocol == "chat":
        p.update(tools=[{"type": "function", "function": fn}], tool_choice={"type": "function", "function": {"name": name}})
    elif protocol == "responses":
        p.update(tools=[{"type": "function", **fn}], tool_choice={"type": "function", "name": name})
    elif protocol == "anthropic":
        p.update(tools=[{"name": name, "description": fn["description"], "input_schema": schema}], tool_choice={"type": "tool", "name": name})
    else:
        p.update(tools=[{"functionDeclarations": [fn]}], toolConfig={"functionCallingConfig": {"mode": "ANY", "allowedFunctionNames": [name]}})
    return p


def tool_history(protocol, first, response, marker):
    _, assistant, _ = read_answer(protocol, response)
    name = "matrix_echo"
    try:
        if protocol == "chat":
            call = assistant["tool_calls"][0]
            args = json.loads(call["function"]["arguments"])
            ident = call["id"]
            if call["function"]["name"] != name or not ident:
                raise MatrixError("wrong_tool_identity")
            # Preserve the assistant tool message and use its exact ID.
            result = {"role": "tool", "tool_call_id": ident, "content": marker}
            history = [first, assistant, result]
        elif protocol == "responses":
            call = next(i for i in assistant if i.get("type") == "function_call")
            args = json.loads(call["arguments"])
            if call["name"] != name or not call["call_id"]:
                raise MatrixError("wrong_tool_identity")
            history = [first, *assistant, {"type": "function_call_output", "call_id": call["call_id"], "output": marker}]
        elif protocol == "anthropic":
            call = next(i for i in assistant["content"] if i.get("type") == "tool_use")
            args = call["input"]
            if call["name"] != name or not call["id"]:
                raise MatrixError("wrong_tool_identity")
            history = [first, assistant, {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call["id"], "content": marker}]}]
        else:
            call = next(i["functionCall"] for i in assistant["parts"] if "functionCall" in i)
            args = call["args"]
            if call["name"] != name:
                raise MatrixError("wrong_tool_identity")
            result = {"name": name, "response": {"value": marker}}
            if call.get("id"):
                result["id"] = call["id"]
            history = [first, assistant, {"role": "user", "parts": [{"functionResponse": result}]}]
        if args.get("value") != marker:
            raise MatrixError("wrong_tool_arguments")
        return history
    except (KeyError, IndexError, TypeError, AttributeError, StopIteration, AssertionError, ValueError):
        raise MatrixError("missing_or_invalid_tool_call") from None


def validate_targets(raw):
    data = json.loads(raw)
    if not isinstance(data, list) or not data or len(data) > 100:
        raise ValueError("targets must be a nonempty JSON array of at most 100 entries")
    seen = set()
    for target in data:
        if not isinstance(target, dict) or set(target) - {"model", "protocol", "tools", "fields", "tokens", "cache_write", "negative", "vision"}:
            raise ValueError("invalid target keys")
        model, proto = target.get("model"), target.get("protocol")
        if not isinstance(model, str) or not model or len(model) > 200 or proto not in PROTOCOLS or (model, proto) in seen:
            raise ValueError("invalid or duplicate model/protocol")
        seen.add((model, proto))
        if target.get("cache_write") and proto == "gemini":
            raise ValueError("Gemini does not expose this cache-write aggregate")
        if any(type(target.get(flag, False)) is not bool for flag in ("tools", "fields", "cache_write", "negative", "vision")):
            raise ValueError("tools/fields/cache_write/negative/vision must be booleans")
        if type(target.get("tokens", 128)) is not int or not 32 <= target.get("tokens", 128) <= 512:
            raise ValueError("tokens must be an integer in 32..512")
    return data


def run(client, targets):
    rows = []
    def case(target, name, action):
        before, started = client.count, time.monotonic()
        row = {"model": target["model"], "protocol": target["protocol"], "case": name}
        result = None
        try:
            result, detail = action()
            row.update(status="pass", **detail)
        except MatrixError as e:
            row.update(status="blocked" if e.kind == "request_budget_exhausted" else "fail", kind=e.kind, **e.detail)
        row.update(requests=client.count-before, elapsed_ms=round((time.monotonic()-started)*1000))
        rows.append(row)
        return result

    discovery = case({"model": "*", "protocol": "catalog"}, "list_models",
                     lambda: client.exchange("chat", "", None))
    if discovery is not None:
        items = discovery.get("data")
        if not isinstance(items, list) or any(not isinstance(i, dict) or not isinstance(i.get("id"), str) for i in items):
            rows[-1].update(status="fail", kind="missing_model_catalog")
        else:
            available = {i["id"] for i in items}
            for target in targets:
                rows.append({"model":target["model"],"protocol":target["protocol"],"case":"catalog_membership","status":"pass" if target["model"] in available else "fail","requests":0})
    for target in targets:
        proto, model, tokens = target["protocol"], target["model"], target.get("tokens", 128)
        marker = "LMM" + secrets.token_hex(4).upper()
        first = user(proto, "Remember the code " + marker + ". Reply with that exact code only. UTF-8 check: 中文。")
        def nonstream(messages, mutate=lambda p: p, expected=marker, exact=False):
            response, detail = client.exchange(proto, model, mutate(payload(proto, model, messages, tokens)))
            ensure_finished(proto, response, detail)
            answer, assistant, usage = read_answer(proto, response)
            matches = isinstance(answer, str) and (answer.strip().upper().rstrip(".") == expected if exact else expected in answer)
            if not matches:
                raise MatrixError("expected_marker_missing", **detail)
            if not usage:
                raise MatrixError("missing_usage", **detail)
            detail |= {"usage_present": usage} | usage_evidence(proto, response.get("usageMetadata" if proto=="gemini" else "usage"))
            ensure_usage(detail,target)
            return assistant, detail
        history = case(target, "text", lambda: nonstream([first]))
        if history is None:
            for name in ("multi_turn", "third_turn"):
                rows.append({"model":model,"protocol":proto,"case":name,"status":"blocked","kind":"text_prerequisite","requests":0})
        else:
            previous = history if proto == "responses" else [history]
            second = user(proto, "What code did I ask you to remember? Reply only with it.")
            second_history = case(target, "multi_turn", lambda: nonstream([first, *previous, second]))
            if second_history is None:
                rows.append({"model":model,"protocol":proto,"case":"third_turn","status":"blocked","kind":"second_turn_prerequisite","requests":0})
            else:
                second_items = second_history if proto == "responses" else [second_history]
                case(target, "third_turn", lambda: nonstream([first, *previous, second, *second_items, user(proto, "Repeat the original code once more.")]))
        def streamed():
            p = payload(proto, model, [first], tokens, True)
            if proto == "chat":
                p["stream_options"] = {"include_usage": True}
            answer, detail = client.exchange(proto, model, p, True)
            ensure_usage(detail,target)
            if marker not in answer:
                raise MatrixError("expected_marker_missing", **detail)
            return answer, detail
        case(target, "stream", streamed)
        if target.get("fields"):
            variants = {
                "chat": [("metadata", {"metadata":{"matrix":"probe"}}), ("legacy_max_tokens", {"max_tokens":tokens}), ("equal_output_alias", {"max_tokens":tokens,"max_completion_tokens":tokens})],
                "responses": [("originator", {"originator":"codex_cli_rs"}), ("client_metadata", {"client_metadata":{"originator":"codex_cli_rs","turn_id":"matrix-turn"}}), ("metadata", {"metadata":{"matrix":"probe"}}), ("equal_output_alias", {"max_tokens":tokens,"max_output_tokens":tokens})],
                "anthropic": [("metadata", {"metadata":{"user_id":"matrix-test"}}), ("fractional_sampling", {"temperature":0.2})],
                "gemini": [("generation_config", {"generationConfig":{"maxOutputTokens":tokens,"temperature":0.2}})],
            }[proto]
            for name, fields in variants:
                def mutate(p):
                    if name == "legacy_max_tokens":
                        p.pop("max_completion_tokens", None)
                    return p | fields
                case(target, "field_" + name, lambda: nonstream([first], mutate))
        if target.get("negative"):
            field = {"chat":"messages","responses":"input","anthropic":"messages","gemini":"contents"}[proto]
            def reject(p, expected_field):
                try:
                    client.exchange(proto, model, p)
                except MatrixError as err:
                    if err.kind != "http_error" or err.detail.get("http") not in (400, 422):
                        raise
                    info = err.detail
                    if not any(k in info for k in ("code", "type", "provider_status", "param", "field_hint", "message_class")):
                        raise MatrixError("unstructured_validation_error", **info) from None
                    attributed = any(expected_field in str(info.get(k, "")) for k in ("param", "field_hint"))
                    return None, info | {"expected_field":expected_field, "field_attributed":attributed}
                raise MatrixError("invalid_request_accepted", expected_field=expected_field)
            base = payload(proto, model, [first], tokens)
            missing = dict(base)
            missing.pop(field)
            case(target, "negative_missing_input", lambda: reject(missing, field))
            case(target, "negative_invalid_input_type", lambda: reject(base | {field: 7}, field))
            if proto != "gemini":
                missing_model = dict(base)
                missing_model.pop("model")
                case(target, "negative_missing_model", lambda: reject(missing_model, "model"))
            if proto in ("chat", "responses"):
                case(target, "negative_conflicting_limit", lambda: reject(base | {"max_tokens":tokens + 1}, "max_tokens"))
        if target.get("vision"):
            color = secrets.choice(("RED", "GREEN", "BLUE"))
            case(target, "image_input", lambda: nonstream([image_message(proto, color)], expected=color, exact=True))
        if target.get("tools"):
            request = user(proto, "Call matrix_echo with value " + marker + ". After the tool result, reply with that exact value.")
            def invoke():
                response, detail = client.exchange(proto, model, tools_payload(proto, payload(proto, model, [request], tokens)))
                ensure_finished(proto, response, detail, tool=True)
                _, _, usage = read_answer(proto, response)
                if not usage:
                    raise MatrixError("missing_usage", **detail)
                detail |= usage_evidence(proto,response.get("usageMetadata" if proto=="gemini" else "usage"))
                ensure_usage(detail,target)
                return tool_history(proto, request, response, marker), detail
            history = case(target, "tool_call", invoke)
            if history is None:
                rows.append({"model":model,"protocol":proto,"case":"tool_result","status":"blocked","kind":"tool_prerequisite","requests":0})
            else:
                def follow(p):
                    tools_payload(proto,p)
                    p.pop("tool_choice", None)
                    p.pop("toolConfig", None)
                    return p
                case(target, "tool_result", lambda: nonstream(history, follow))
    return {"requests":client.count, "request_budget":client.limit, "results":rows,
            "summary":{s:sum(r["status"]==s for r in rows) for s in ("pass","fail","blocked")}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default=os.environ.get("LMM_MATRIX_ORIGIN", "https://api.lmm.best"))
    parser.add_argument("--targets", default=os.environ.get("LMM_MATRIX_TARGETS"))
    parser.add_argument("--max-requests", type=int, default=os.environ.get("LMM_MATRIX_MAX_REQUESTS", "30"))
    parser.add_argument("--timeout", type=int, default=45)
    parser.add_argument("--output", default="live-matrix.json")
    args = parser.parse_args()
    key = os.environ.get("LMM_MATRIX_API_KEY")
    if not key:
        parser.error("LMM_MATRIX_API_KEY (dedicated limited test key) is required")
    if not args.targets or not 1 <= args.max_requests <= 200 or not 1 <= args.timeout <= 120:
        parser.error("explicit targets, 1..200 requests and 1..120 seconds required")
    try:
        targets = validate_targets(args.targets)
        client = Client(args.base, key, args.max_requests, args.timeout)
    except ValueError:
        parser.error("invalid targets or base")
    report = run(client, targets)
    # Never include a credential even if a broken provider echoes it as an error code.
    for row in report["results"]:
        for field, value in list(row.items()):
            if isinstance(value, str) and key in value:
                row[field] = "[redacted]"
    report["origin"] = client.base
    report["platform"] = sys.platform
    report["python"] = sys.version.split()[0]
    report["runner_revision"] = os.environ.get("GITHUB_SHA")
    with open(args.output, "w", encoding="utf-8") as f:
        json.dump(report, f, ensure_ascii=False, indent=2)
        f.write("\n")
    print(json.dumps(report["summary"]), "requests:", report["requests"])
    return 0 if not report["summary"]["fail"] and not report["summary"]["blocked"] else 1


if __name__ == "__main__":
    sys.exit(main())
