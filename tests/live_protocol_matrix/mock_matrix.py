#!/usr/bin/env python3
"""Real loopback HTTP exercise of the portable matrix; never uses an API key or internet."""
from __future__ import annotations

import argparse
import base64
import http.server
import json
from pathlib import Path
import re
import secrets
import struct
import sys
import threading
import urllib.parse
import urllib.request
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from mocklab import models
from live_matrix import Client, MatrixError, NoRedirect, PROTOCOLS, ensure_finished, ensure_usage, payload, run, tool_history, tools_payload, usage_evidence, user

MAX_REQUEST = 128 * 1024
MODEL = {p: "mock-" + p for p in PROTOCOLS}
INPUT = {"chat": "messages", "responses": "input", "anthropic": "messages", "gemini": "contents"}
MARKER = re.compile(r"LMM[A-F0-9]{8}")


class Reject(Exception):
    def __init__(self, field, kind="invalid"):
        self.field, self.kind = field, kind


def field_error(proto, field, kind):
    code = {"missing": "missing_required_parameter", "invalid": "invalid_type",
            "conflict": "conflicting_parameters"}[kind]
    message = {"missing": "Missing required field", "invalid": "Invalid field",
               "conflict": "Conflicting parameter"}[kind] + " " + field
    if proto == "gemini":
        return {"error": {"code": 400, "status": "INVALID_ARGUMENT", "message": message,
                          "details": [{"fieldViolations": [{"field": field}]}]}}
    if proto == "anthropic":
        return {"type": "error", "error": {"type": "invalid_request_error", "message": message}}
    return {"error": {"type": "invalid_request_error", "code": code, "param": field, "message": message}}


def message_text(item):
    content = item.get("parts", item.get("content", ""))
    if isinstance(content, str):
        return content
    if not isinstance(content, list):
        raise Reject("content")
    return "".join(p.get("text", "") for p in content if isinstance(p, dict) and isinstance(p.get("text"), str))


def image_color(proto, item):
    """Inspect the supplied fixture bytes, not the natural-language prompt."""
    parts = item.get("parts" if proto == "gemini" else "content")
    if not isinstance(parts, list):
        return None
    image = next((p for p in parts if isinstance(p, dict) and
                  (p.get("type") in ("image_url", "input_image", "image") or "inlineData" in p)), None)
    if image is None:
        return None
    try:
        if proto == "chat":
            encoded = image["image_url"]["url"].split("data:image/png;base64,", 1)[1]
        elif proto == "responses":
            encoded = image["image_url"].split("data:image/png;base64,", 1)[1]
        elif proto == "anthropic":
            assert image["source"]["media_type"] == "image/png"
            encoded = image["source"]["data"]
        else:
            assert image["inlineData"]["mimeType"] == "image/png"
            encoded = image["inlineData"]["data"]
        png = base64.b64decode(encoded, validate=True)
        assert png[:8] == b"\x89PNG\r\n\x1a\n"
        offset, compressed, dimensions = 8, bytearray(), None
        while offset + 12 <= len(png):
            size = struct.unpack(">I", png[offset:offset+4])[0]
            kind = png[offset+4:offset+8]
            value = png[offset+8:offset+8+size]
            end = offset + 12 + size
            assert end <= len(png)
            assert struct.unpack(">I", png[end-4:end])[0] == zlib.crc32(kind+value) & 0xffffffff
            if kind == b"IHDR":
                dimensions = struct.unpack(">IIBBBBB", value)
            elif kind == b"IDAT":
                compressed.extend(value)
            offset = end
        assert offset == len(png) and dimensions == (32, 32, 8, 2, 0, 0, 0)
        decompressor = zlib.decompressobj()
        pixels = decompressor.decompress(bytes(compressed), 32*97+1)
        assert decompressor.eof and not decompressor.unconsumed_tail
        for color, rgb in (("RED", b"\xff\x00\x00"), ("GREEN", b"\x00\xff\x00"), ("BLUE", b"\x00\x00\xff")):
            if pixels == (b"\x00" + rgb*32)*32:
                return color
    except (AssertionError, ValueError, TypeError, KeyError, IndexError, zlib.error, struct.error):
        pass
    raise Reject("content")


def check_tool_result(proto, items, marker, ident):
    if len(items) != 3:
        raise Reject(INPUT[proto])
    assistant, result = items[1:]
    try:
        if proto == "chat":
            call = assistant["tool_calls"][0]
            assert assistant["role"] == "assistant" and call["id"] == "call_" + ident
            assert call["function"]["name"] == "matrix_echo"
            args = json.loads(call["function"]["arguments"])
            assert result["role"] == "tool" and result["tool_call_id"] == call["id"]
            value = result["content"]
        elif proto == "responses":
            assert assistant["type"] == "function_call" and assistant["id"] == "fc_" + ident
            assert assistant["call_id"] == "call_" + ident and assistant["name"] == "matrix_echo"
            args = json.loads(assistant["arguments"])
            assert result["type"] == "function_call_output" and result["call_id"] == assistant["call_id"]
            value = result["output"]
        elif proto == "anthropic":
            assert assistant["role"] == "assistant" and result["role"] == "user"
            call = assistant["content"][0]
            assert call["type"] == "tool_use" and call["id"] == "toolu_" + ident and call["name"] == "matrix_echo"
            args = call["input"]
            tool_result = result["content"][0]
            assert tool_result["type"] == "tool_result" and tool_result["tool_use_id"] == call["id"]
            value = tool_result["content"]
        else:
            assert assistant["role"] == "model" and result["role"] == "user"
            call = assistant["parts"][0]["functionCall"]
            assert call["id"] == "call_" + ident and call["name"] == "matrix_echo"
            args = call["args"]
            tool_result = result["parts"][0]["functionResponse"]
            assert tool_result["id"] == call["id"] and tool_result["name"] == call["name"]
            value = tool_result["response"]["value"]
        assert args == {"value": marker} and value == marker
    except (KeyError, IndexError, TypeError, ValueError, AssertionError):
        raise Reject("call_id") from None


class MockServer(http.server.ThreadingHTTPServer):
    daemon_threads = True
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.key = "local-only-" + secrets.token_hex(12)
        self.lock = threading.Lock()
        self.hits = 0
        self.tools = {}
        self.fault = None

    def count(self):
        with self.lock:
            self.hits += 1
            return "case-" + str(self.hits)

    def answer(self, proto, body, ident):
        field = INPUT[proto]
        if proto != "gemini" and "model" not in body:
            raise Reject("model", "missing")
        if proto != "gemini" and body["model"] != MODEL[proto]:
            raise Reject("model")
        if field not in body:
            raise Reject(field, "missing")
        items = body[field]
        if not isinstance(items, list) or not items or not all(isinstance(i, dict) for i in items):
            raise Reject(field)
        token_fields = {"chat": ("max_tokens", "max_completion_tokens"),
                        "responses": ("max_tokens", "max_output_tokens"),
                        "anthropic": ("max_tokens",), "gemini": ()}[proto]
        caps = [body[k] for k in token_fields if k in body]
        if caps and any(type(v) is not int or v <= 0 for v in caps):
            raise Reject(token_fields[0])
        if len(set(caps)) > 1:
            raise Reject("max_tokens", "conflict")
        if proto == "gemini":
            cfg = body.get("generationConfig")
            if not isinstance(cfg, dict) or type(cfg.get("maxOutputTokens")) is not int:
                raise Reject("generationConfig")
        marker = MARKER.search(message_text(items[0]))
        color = image_color(proto, items[0])
        if color:
            if len(items) != 1 or marker:
                raise Reject(field)
            return color, False, None
        if not marker:
            raise Reject(field)
        marker = marker.group()
        forced = body.get("tool_choice") is not None or body.get("toolConfig") is not None
        if forced:
            if len(items) != 1 or "matrix_echo" not in message_text(items[0]):
                raise Reject("tools")
            try:
                tool = body["tools"][0]
                if proto == "chat":
                    tool = tool["function"]
                elif proto == "gemini":
                    tool = tool["functionDeclarations"][0]
                schema = tool["input_schema" if proto == "anthropic" else "parameters"]
                assert tool["name"] == "matrix_echo" and "value" in schema["required"]
                assert schema["properties"]["value"]["type"] == "string"
            except (AssertionError, KeyError, IndexError, TypeError):
                raise Reject("tools") from None
            with self.lock:
                self.tools[(proto, marker)] = ident
            return marker, True, json.dumps({"value": marker})
        if "matrix_echo" in message_text(items[0]):
            with self.lock:
                prior = self.tools.get((proto, marker))
            if prior is None:
                raise Reject("call_id")
            check_tool_result(proto, items, marker, prior)
            return marker, False, None
        if len(items) not in (1, 3, 5):
            raise Reject(field)
        if message_text(items[0]).startswith("Remember the code ") and "中文" not in message_text(items[0]):
            raise Reject(field)
        for index in range(1, len(items), 2):
            role = "model" if proto == "gemini" else "assistant"
            if items[index].get("role") != role or message_text(items[index]) != marker:
                raise Reject(field)
            if items[index+1].get("role") != "user" or MARKER.search(message_text(items[index+1])):
                raise Reject(field)
        return marker, False, None


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send_data(self, status, data, ident, *, content_type="application/json", truncated=False):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("x-request-id", ident)
        self.send_header("Content-Length", str(len(data) + (32 if truncated else 0)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def send_json(self, status, data, ident, **kwargs):
        self.send_data(status, json.dumps(data, ensure_ascii=False).encode("utf-8"), ident, **kwargs)

    def do_GET(self):
        ident = self.server.count()
        if self.path == "/v1/models" and self.headers.get("Authorization") == "Bearer " + self.server.key:
            self.send_json(200, {"data": [{"id": model} for model in MODEL.values()]}, ident)
        else:
            self.send_json(401, {"error": {"type": "authentication_error"}}, ident)

    def do_POST(self):
        ident = self.server.count()
        parsed = urllib.parse.urlsplit(self.path)
        paths = {"/v1/chat/completions": "chat", "/v1/responses": "responses", "/v1/messages": "anthropic"}
        proto = paths.get(parsed.path)
        if proto is None and parsed.path in ("/v1beta/models/mock-gemini:generateContent",
                                               "/v1beta/models/mock-gemini:streamGenerateContent"):
            proto = "gemini"
        if proto is None:
            self.send_json(404, {"error": {"code": "model_not_found"}}, ident)
            return
        header = {"chat": "Authorization", "responses": "Authorization", "anthropic": "x-api-key", "gemini": "x-goog-api-key"}[proto]
        expected = ("Bearer " if header == "Authorization" else "") + self.server.key
        if self.headers.get(header) != expected:
            self.send_json(401, {"error": {"type": "authentication_error"}}, ident)
            return
        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= MAX_REQUEST:
                raise Reject("input")
            body = json.loads(self.rfile.read(size))
            if not isinstance(body, dict):
                raise Reject("input")
            if proto == "anthropic" and not self.headers.get("anthropic-version"):
                raise Reject("metadata", "missing")
            answer, tool, args = self.server.answer(proto, body, ident)
        except (ValueError, Reject) as exc:
            exc = exc if isinstance(exc, Reject) else Reject("input")
            self.send_json(400, field_error(proto, exc.field, exc.kind), ident)
            return
        fault = self.server.fault
        upstream_protocol = {"chat": "openai-chat", "responses": "openai-responses",
                             "anthropic": "anthropic-messages", "gemini": "gemini-generate-content"}[proto]
        if fault in ("rate_limit", "upstream_error"):
            response = models.fault(upstream_protocol, fault)
            self.send_data(response.status, response.body, ident)
            return
        stream = parsed.path.endswith(":streamGenerateContent") if proto == "gemini" else body.get("stream", False)
        renderer = {"chat": models.chat, "responses": models.responses,
                    "anthropic": models.anthropic, "gemini": models.gemini}[proto]
        out, frames = renderer(body, ident, 1, MODEL[proto], answer,
                               [answer[i:i+3] for i in range(0, len(answer), 3)], tool, args,
                               {"input": 10, "output": 4, "cached": 2}, fault == "missing_usage",
                               tool_name="matrix_echo", tool_id="call_" + ident)
        if stream:
            if fault == "truncated_sse":
                frames = frames[:-1]
            self.send_data(200, b"".join(frames), ident, content_type="text/event-stream")
        else:
            if fault == "bad_total":
                if proto == "gemini":
                    out["usageMetadata"]["totalTokenCount"] = 1
                else:
                    out["usage"]["total_tokens"] = 1
            if fault == "wrong_finish":
                if proto == "chat":
                    out["choices"][0]["finish_reason"] = "length"
                elif proto == "responses":
                    out["status"] = "incomplete"
                elif proto == "anthropic":
                    out["stop_reason"] = "max_tokens"
                else:
                    out["candidates"][0]["finishReason"] = "MAX_TOKENS"
            if fault == "malformed_json":
                self.send_data(200, b"{invalid", ident)
                return
            self.send_json(200, out, ident, truncated=fault == "http_truncated")


def mock_client(server, budget=200, key=None):
    client = Client("http://127.0.0.1:" + str(server.server_port), key or server.key, budget, 4)
    # Do not use a machine's configured proxy, even for loopback.
    client.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)
    return client


def fault_matrix(server, client):
    rows = []
    expected = {"rate_limit": ("http_error", 429), "upstream_error": ("http_error", 503),
                "missing_usage": ("missing_usage_fields", 200),
                "wrong_finish": ("non_success_finish", 200),
                "http_truncated": ("truncated_http_body", 200),
                "malformed_json": ("malformed_response", 200),
                "truncated_sse": ("sse_missing_terminal", 200),
                "bad_total": ("inconsistent_usage", 200)}
    for proto in PROTOCOLS:
        for fault, (kind, status) in expected.items():
            if fault == "bad_total" and proto == "anthropic":
                continue  # Anthropic omits inclusive total_tokens.
            # Gemini has no separate SSE terminator. Missing final data/usage is
            # nevertheless a missing terminal for the multi-frame fixture.
            server.fault = fault
            before = client.count
            row = {"protocol": proto, "fault": fault, "expected_kind": kind}
            stream = fault == "truncated_sse"
            request = payload(proto, MODEL[proto], [user(proto, "Remember LMM1234ABCD")], 128, stream)
            if proto == "chat" and stream:
                request["stream_options"] = {"include_usage": True}
            try:
                obj, detail = client.exchange(proto, MODEL[proto], request, stream)
                if not stream:
                    ensure_finished(proto, obj, detail)
                    detail |= usage_evidence(proto, obj.get("usageMetadata" if proto == "gemini" else "usage"))
                ensure_usage(detail, {"tokens": 128})
                row.update(status="fail", actual_kind="unexpected_success")
            except MatrixError as exc:
                row.update(status="pass" if exc.kind == kind and exc.detail.get("http") == status else "fail",
                           actual_kind=exc.kind, http=exc.detail.get("http"))
            finally:
                server.fault = None
            row["requests"] = client.count - before
            rows.append(row)
        # Exercise the provider's rejecting path with the wrong result identity,
        # not just a successful tool call. The original call must be dispatched once.
        before = client.count
        request = user(proto, "Call matrix_echo with value LMM1234ABCD.")
        obj, _ = client.exchange(proto, MODEL[proto], tools_payload(proto, payload(proto, MODEL[proto], [request], 128)))
        history = tool_history(proto, request, obj, "LMM1234ABCD")
        if proto == "chat":
            history[-1]["tool_call_id"] = "wrong"
        elif proto == "responses":
            history[-1]["call_id"] = "wrong"
        elif proto == "anthropic":
            history[-1]["content"][0]["tool_use_id"] = "wrong"
        else:
            history[-1]["parts"][0]["functionResponse"]["id"] = "wrong"
        follow = tools_payload(proto, payload(proto, MODEL[proto], history, 128))
        follow.pop("tool_choice", None)
        follow.pop("toolConfig", None)
        row = {"protocol": proto, "fault": "wrong_tool_id", "expected_kind": "http_error"}
        try:
            client.exchange(proto, MODEL[proto], follow)
            row.update(status="fail", actual_kind="unexpected_success")
        except MatrixError as exc:
            row.update(status="pass" if exc.kind=="http_error" and exc.detail.get("http")==400 else "fail",
                       actual_kind=exc.kind, http=exc.detail.get("http"))
        row["requests"] = client.count - before
        rows.append(row)
        before = client.count
        original_key = client.key
        client.key = "wrong-local-only-key"
        row = {"protocol": proto, "fault": "wrong_credential", "expected_kind": "http_error"}
        try:
            client.exchange(proto, MODEL[proto], payload(proto, MODEL[proto], [user(proto, "Remember LMM1234ABCD")],128))
            row.update(status="fail", actual_kind="unexpected_success")
        except MatrixError as exc:
            row.update(status="pass" if exc.kind=="http_error" and exc.detail.get("http")==401 else "fail",
                       actual_kind=exc.kind, http=exc.detail.get("http"))
        finally:
            client.key = original_key
        row["requests"] = client.count - before
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", default="mock-matrix.json")
    args = parser.parse_args()
    with MockServer() as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            client = mock_client(server)
            targets = [{"model": MODEL[p], "protocol": p, "fields": True, "tools": True, "negative": True,
                        "vision": True, "cache_write": p == "anthropic"} for p in PROTOCOLS]
            report = run(client, targets)
            report["faults"] = fault_matrix(server, client)
            report["mode"] = "synthetic_loopback_http_no_external_provider"
            report["mock_requests"] = client.count
            report["server_requests"] = server.hits
            report["fault_summary"] = {s: sum(r["status"] == s for r in report["faults"]) for s in ("pass", "fail")}
            # Every intended request must reach this server exactly once.
            report["request_counts_match"] = client.count == server.hits
        finally:
            server.shutdown()
            thread.join()
    Path(args.output).write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"matrix": report["summary"], "faults": report["fault_summary"],
                      "requests": report["mock_requests"], "request_counts_match": report["request_counts_match"]}))
    return int(bool(report["summary"]["fail"] or report["summary"]["blocked"] or
                    report["fault_summary"]["fail"] or not report["request_counts_match"]))


if __name__ == "__main__":
    sys.exit(main())
