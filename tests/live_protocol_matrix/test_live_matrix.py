import base64
import json
import struct
import zlib
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from live_matrix import Client, MatrixError, error_details, parse_sse, stream_answer, tool_history, validate_targets, valid_base, run, usage_evidence, ensure_usage, ensure_finished, image_message


def frames(*objects):
    return parse_sse([line for obj in objects for line in [
        b"data: " + (obj.encode() if isinstance(obj, str) else json.dumps(obj).encode()) + b"\r\n", b"\r\n"]])


class MatrixTests(unittest.TestCase):
    def test_four_protocol_streams(self):
        inputs = {
            "chat": ({"choices":[{"delta":{"content":"中文"},"finish_reason":"stop"}]}, {"choices":[],"usage":{}}, "[DONE]"),
            "responses": ({"type":"response.output_text.delta","delta":"中文"},{"type":"response.completed","response":{"status":"completed","usage":{}}}),
            "anthropic": ({"type":"message_start","message":{"usage":{}}},{"type":"content_block_delta","delta":{"text":"中文"}},{"type":"message_delta","delta":{"stop_reason":"end_turn"}},{"type":"message_stop"}),
            "gemini": ({"candidates":[{"content":{"parts":[{"text":"中文"}]},"finishReason":"STOP"}],"usageMetadata":{}},),
        }
        for proto, wire in inputs.items():
            with self.subTest(proto=proto):
                self.assertEqual(stream_answer(proto,frames(*wire))[0],"中文")

    def test_truncated_no_terminal_and_missing_usage(self):
        with self.assertRaisesRegex(MatrixError,"sse_incomplete_frame"):
            list(parse_sse([b"data: {}\r\n"]))
        with self.assertRaisesRegex(MatrixError,"sse_missing_terminal"):
            stream_answer("responses",frames({"type":"response.output_text.delta","delta":"x"}))
        with self.assertRaisesRegex(MatrixError,"sse_missing_usage"):
            stream_answer("chat",frames({"choices":[{"delta":{"content":"x"},"finish_reason":"stop"}]},"[DONE]"))
        with self.assertRaisesRegex(MatrixError,"sse_after_terminal"):
            stream_answer("chat",frames({"choices":[{"delta":{"content":"x"},"finish_reason":"stop"}]},{"usage":{}},"[DONE]",{}))

    def test_sse_multiline_comment_and_bare_crlf(self):
        self.assertEqual(list(parse_sse([b": ping\r\n",b"event: delta\r\n",b'data: {"x":\r\n',b"data: 1}\r\n",b"\r\n"])),[("delta",{"x":1})])

    def test_diagnostics_dont_dump_body(self):
        self.assertEqual(error_details({"error":{"code":"invalid_request","message":"Unknown field 'client_metadata' secret value other words"}}),{"code":"invalid_request","field_hint":"client_metadata"})
        self.assertEqual(error_details({"error":{"message":"secret value other words"}}),{})
        evidence=error_details({"error":{"code":"sk-secret-upstream","type":"private-prompt","param":"unknown-user-key","message":"Unknown field private-token"}})
        self.assertEqual(evidence,{"code":"unrecognized","type":"unrecognized","param":"unrecognized","field_hint":"unrecognized"})

    def test_target_guard(self):
        self.assertEqual(validate_targets('[{"model":"m","protocol":"responses"}]')[0]["model"],"m")
        for raw in ('[]','[{"model":"m","protocol":"other"}]','[{"model":"m","protocol":"chat","tokens":9999}]','[{"model":"m","protocol":"chat"},{"model":"m","protocol":"chat"}]'):
            with self.assertRaises(ValueError):
                validate_targets(raw)
        for url in ("http://outside.example","https://secret@host","https://host/path"):
            with self.assertRaises(ValueError):
                valid_base(url)

    def test_tool_identity_native(self):
        marker="XYZ"
        cases={
            "chat": {"choices":[{"message":{"role":"assistant","tool_calls":[{"id":"chat-id","function":{"name":"matrix_echo","arguments":'{"value":"XYZ"}'}}]}}]},
            "responses": {"output":[{"type":"function_call","id":"item-id","call_id":"call-id","name":"matrix_echo","arguments":'{"value":"XYZ"}'}]},
            "anthropic": {"content":[{"type":"tool_use","id":"anthropic-id","name":"matrix_echo","input":{"value":"XYZ"}}]},
            "gemini": {"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"name":"matrix_echo","id":"gemini-id","args":{"value":"XYZ"}},"thoughtSignature":"opaque"}]}}]},
        }
        expected={"chat":"chat-id","responses":"call-id","anthropic":"anthropic-id","gemini":"gemini-id"}
        for proto,response in cases.items():
            with self.subTest(proto=proto):
                history=tool_history(proto,{"role":"user"},response,marker)
                self.assertIn(expected[proto],json.dumps(history[-1]))
                if proto=="responses":
                    self.assertNotIn("item-id",json.dumps(history[-1]))
                if proto=="gemini":
                    self.assertIn("thoughtSignature",json.dumps(history[-2]))

    def test_loopback_http_and_budget(self):
        seen=[]
        class Server(BaseHTTPRequestHandler):
            def log_message(self,*args): pass
            def do_GET(self):
                seen.append(self.headers.get("Authorization"))
                body=b'{"data":[{"id":"m"}]}'
                self.send_response(200);self.end_headers();self.wfile.write(body)
            def do_POST(self):
                body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                seen.append(body)
                self.send_response(400);self.end_headers()
                self.wfile.write(b'{"error":{"message":"Unknown field client_metadata","param":"client_metadata"}}')
        with ThreadingHTTPServer(("127.0.0.1",0),Server) as server:
            thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
            try:
                client=Client("http://127.0.0.1:"+str(server.server_port),"synthetic-only",2,4)
                result=run(client,[{"model":"m","protocol":"responses","tools":True,"fields":True}])
                self.assertEqual(result["requests"],2)
                self.assertEqual(seen[0],"Bearer synthetic-only")
                self.assertEqual(seen[1]["model"],"m")
                self.assertEqual(result["results"][2]["field_hint"],"client_metadata")
                self.assertGreater(result["summary"]["blocked"],0)
                self.assertNotIn("synthetic-only",json.dumps(result))
            finally:
                server.shutdown();thread.join()

    def test_three_turn_and_tool_followup_use_actual_history(self):
        class SyntheticClient:
            count = 0
            limit = 100
            calls = []
            def exchange(self, protocol, model, request=None, stream=False):
                self.count += 1
                if request is None:
                    return {"data":[{"id":"m"}]}, {"http":200}
                self.calls.append(request)
                import re
                marker = re.search(r"LMM[A-F0-9]{8}", json.dumps(request)).group()
                if stream:
                    return marker, {"http":200,"terminal":True,"usage_present":True,**usage_evidence("responses",{"input_tokens":5,"output_tokens":4})}
                messages=request["input"]
                if request.get("tool_choice"):
                    return {"status":"completed","output":[{"type":"function_call","id":"item-id","call_id":"call-id","name":"matrix_echo","arguments":json.dumps({"value":marker})}],"usage":{"input_tokens":5,"output_tokens":4}},{"http":200}
                if any(i.get("type")=="function_call_output" for i in messages):
                    self_history = messages[-1]
                    if self_history["call_id"] != "call-id":
                        raise MatrixError("wrong_history")
                return {"status":"completed","output":[{"type":"message","id":"received-message","role":"assistant","content":[{"type":"output_text","text":marker}]}],"usage":{"input_tokens":5,"output_tokens":4}},{"http":200}
        client=SyntheticClient()
        results=run(client,[{"model":"m","protocol":"responses","fields":True,"tools":True}])
        self.assertEqual(results["summary"]["fail"],0)
        self.assertEqual(results["summary"]["blocked"],0)
        self.assertEqual(results["requests"],11)
        self.assertEqual(client.calls[1]["input"][1]["id"],"received-message")
        self.assertEqual(len(client.calls[2]["input"]),5)
        self.assertEqual(client.calls[-1]["input"][-1]["call_id"],"call-id")

    def test_nullable_provider_error_and_real_error_envelope(self):
        class Server(BaseHTTPRequestHandler):
            def log_message(self,*args): pass
            def do_GET(self):
                self.send_response(200);self.end_headers()
                if self.headers.get("Authorization")=="Bearer null":
                    self.wfile.write(b'{"data":[],"error":null}')
                else:
                    self.wfile.write(b'{"error":{"status":"INVALID_ARGUMENT"}}')
        with ThreadingHTTPServer(("127.0.0.1",0),Server) as server:
            thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
            try:
                origin="http://127.0.0.1:"+str(server.server_port)
                obj,_=Client(origin,"null",2,4).exchange("chat","",None)
                self.assertIsNone(obj["error"])
                with self.assertRaisesRegex(MatrixError,"http_success_error_object") as caught:
                    Client(origin,"synthetic",2,4).exchange("chat","",None)
                self.assertEqual(caught.exception.detail["provider_status"],"INVALID_ARGUMENT")
            finally:
                server.shutdown();thread.join()

    def test_redirect_not_followed(self):
        paths=[]
        class Server(BaseHTTPRequestHandler):
            def log_message(self,*args): pass
            def do_GET(self):
                paths.append(self.path)
                self.send_response(302)
                self.send_header("Location","/unexpected")
                self.end_headers()
        with ThreadingHTTPServer(("127.0.0.1",0),Server) as server:
            thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
            try:
                client=Client("http://127.0.0.1:"+str(server.server_port),"synthetic-only",5,4)
                with self.assertRaisesRegex(MatrixError,"http_error"):
                    client.exchange("chat","",None)
                self.assertEqual(paths,["/v1/models"])
            finally:
                server.shutdown();thread.join()

    def test_incomplete_nonstream_and_tool_finish_rejected(self):
        bad = {
            "chat":{"choices":[{"finish_reason":"length"}]},
            "responses":{"status":"incomplete"},
            "anthropic":{"stop_reason":"max_tokens"},
            "gemini":{"candidates":[{"finishReason":"MAX_TOKENS"}]},
        }
        for protocol,response in bad.items():
            with self.subTest(protocol=protocol):
                with self.assertRaisesRegex(MatrixError,"non_success_finish"):
                    ensure_finished(protocol,response,{"http":200})
                with self.assertRaisesRegex(MatrixError,"missing_finish_reason"):
                    ensure_finished(protocol,{},{"http":200})
        ensure_finished("chat",{"choices":[{"finish_reason":"tool_calls"}]}, {},tool=True)
        ensure_finished("anthropic",{"stop_reason":"tool_use"}, {},tool=True)

    def test_stream_partial_success_marker_is_not_success(self):
        bad = {
            "chat":({"choices":[{"delta":{"content":"marker"},"finish_reason":"length"}]}, {"usage":{}}, "[DONE]"),
            "responses":({"type":"response.output_text.delta","delta":"marker"}, {"type":"response.completed","response":{"status":"incomplete","usage":{}}}),
            "anthropic":({"type":"message_start","message":{"usage":{}}},{"type":"content_block_delta","delta":{"text":"marker"}},{"type":"message_delta","delta":{"stop_reason":"max_tokens"}},{"type":"message_stop"}),
            "gemini":({"candidates":[{"content":{"parts":[{"text":"marker"}]},"finishReason":"MAX_TOKENS"}],"usageMetadata":{}},),
        }
        for proto,wire in bad.items():
            with self.subTest(proto=proto):
                with self.assertRaisesRegex(MatrixError,"sse_non_success_finish"):
                    stream_answer(proto,frames(*wire))
        with self.assertRaisesRegex(MatrixError,"sse_missing_finish_reason"):
            stream_answer("anthropic", frames({"type":"message_start","message":{"usage":{}}},{"type":"content_block_delta","delta":{"text":"marker"}},{"type":"message_stop"}))

    def test_http_truncation_keeps_case_evidence(self):
        class Server(BaseHTTPRequestHandler):
            def log_message(self,*args): pass
            def do_GET(self):
                body=b'{"data":[{"id":"m"}]}'
                self.send_response(200)
                self.send_header("Content-Length",str(len(body)+20))
                self.send_header("x-request-id","matrix-truncated")
                self.end_headers()
                self.wfile.write(body)
        with ThreadingHTTPServer(("127.0.0.1",0),Server) as server:
            thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
            try:
                c=Client("http://127.0.0.1:"+str(server.server_port),"synthetic-only",1,4)
                with self.assertRaisesRegex(MatrixError,"truncated_http_body") as caught:
                    c.exchange("chat","",None)
                self.assertEqual(caught.exception.detail["request_id"],"matrix-truncated")
                self.assertEqual(caught.exception.detail["http"],200)
            finally:
                server.shutdown();thread.join()

    def test_negative_matrix_probes_distinguish_validation_and_success(self):
        class ProbeClient:
            count=0
            limit=100
            def exchange(self,proto,model,p=None,stream=False):
                self.count+=1
                if p is None:
                    return {"data":[{"id":"m"}]}, {"http":200}
                field={"chat":"messages","responses":"input","anthropic":"messages","gemini":"contents"}[proto]
                if field not in p:
                    raise MatrixError("http_error",http=400,param=field)
                if isinstance(p[field],int):
                    raise MatrixError("http_error",http=422,param=field)
                if proto!="gemini" and "model" not in p:
                    raise MatrixError("http_error",http=400,param="model")
                if proto in ("chat","responses") and "max_tokens" in p:
                    return {},{"http":200}  # A buggy gateway accepts conflicting aliases.
                raise MatrixError("http_error",http=503,code="overloaded")
        for proto in ("chat","responses","anthropic","gemini"):
            with self.subTest(proto=proto):
                report=run(ProbeClient(),[{"model":"m","protocol":proto,"negative":True}])
                rows={row["case"]:row for row in report["results"]}
                self.assertEqual(rows["negative_missing_input"]["status"],"pass")
                self.assertTrue(rows["negative_missing_input"]["field_attributed"])
                self.assertEqual(rows["negative_invalid_input_type"]["http"],422)
                if proto!="gemini":
                    self.assertEqual(rows["negative_missing_model"]["status"],"pass")
                if proto in ("chat","responses"):
                    self.assertEqual(rows["negative_conflicting_limit"]["kind"],"invalid_request_accepted")

    def test_image_fixture_is_valid_and_protocol_specific(self):
        for proto in ("chat","responses","anthropic","gemini"):
            for color,rgb in (("RED",b"\xff\x00\x00"),("GREEN",b"\x00\xff\x00"),("BLUE",b"\x00\x00\xff")):
                message=image_message(proto,color)
                if proto=="chat":
                    encoded=message["content"][1]["image_url"]["url"].split(",",1)[1]
                elif proto=="responses":
                    encoded=message["content"][1]["image_url"].split(",",1)[1]
                elif proto=="anthropic":
                    encoded=message["content"][1]["source"]["data"]
                else:
                    encoded=message["parts"][1]["inlineData"]["data"]
                png=base64.b64decode(encoded,validate=True)
                self.assertEqual(png[:8],b"\x89PNG\r\n\x1a\n")
                offset=8
                found=False
                while offset<len(png):
                    length=struct.unpack(">I",png[offset:offset+4])[0]
                    kind=png[offset+4:offset+8]
                    data=png[offset+8:offset+8+length]
                    self.assertEqual(struct.unpack(">I",png[offset+8+length:offset+12+length])[0],zlib.crc32(kind+data)&0xffffffff)
                    if kind==b"IDAT":
                        self.assertEqual(zlib.decompress(data),(b"\x00"+rgb*32)*32)
                        found=True
                    offset+=length+12
                self.assertTrue(found)

    def test_structured_error_details(self):
        error={"error":{"status":"INVALID_ARGUMENT","details":[{"fieldViolations":[{"field":"contents[0].parts","description":"SECRET"}]}]}}
        self.assertEqual(error_details(error),{"provider_status":"INVALID_ARGUMENT","param":"contents"})

    def test_usage_optional_counters_and_totals_are_consistent(self):
        fixtures = [
            ("chat",{"prompt_tokens":10,"completion_tokens":2,"total_tokens":9},"inconsistent_usage","usage_total_mismatch"),
            ("responses",{"input_tokens":10,"output_tokens":2,"input_tokens_details":{"cached_tokens":11}},"inconsistent_usage","cache_read_above_input"),
            ("responses",{"input_tokens":10,"output_tokens":2,"output_tokens_details":{"reasoning_tokens":3}},"inconsistent_usage","reasoning_above_output"),
            ("responses",{"input_tokens":10,"output_tokens":2,"cache_creation_input_tokens":4,"input_tokens_details":{"cache_write_tokens":5}},"inconsistent_usage","cache_write_alias_mismatch"),
            ("chat",{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":4,"prompt_cache_miss_tokens":7},"inconsistent_usage","cache_partition_mismatch"),
            ("gemini",{"promptTokenCount":10,"candidatesTokenCount":2,"thoughtsTokenCount":-1},"invalid_usage_fields","thoughtsTokenCount"),
            ("gemini",{"promptTokenCount":10,"candidatesTokenCount":2,"thoughtsTokenCount":5,"totalTokenCount":14},"inconsistent_usage","usage_total_mismatch"),
            ("anthropic",{"input_tokens":1,"output_tokens":2,"cache_read_input_tokens":True},"invalid_usage_fields","cache_read_input_tokens"),
            ("chat",{"prompt_tokens":10,"completion_tokens":2,"prompt_tokens_details":"bad"},"invalid_usage_fields","prompt_tokens_details"),
        ]
        for proto,raw,reason,field in fixtures:
            with self.subTest(proto=proto,reason=reason,field=field):
                detail=usage_evidence(proto,raw)
                with self.assertRaisesRegex(MatrixError,reason):
                    ensure_usage(detail,{"tokens":128})
                self.assertIn(field,detail["usage_invalid"]+detail["usage_inconsistent"])
        # Anthropic cache reads are not a subset of uncached input.
        ensure_usage(usage_evidence("anthropic",{"input_tokens":1,"output_tokens":2,"cache_read_input_tokens":100,"cache_creation_input_tokens":0}),{"cache_write":True})
        # Gemini totals may include undisclosed tool-use prompt tokens.
        ensure_usage(usage_evidence("gemini",{"promptTokenCount":10,"candidatesTokenCount":2,"thoughtsTokenCount":3,"totalTokenCount":20}),{})
        # Null optional counters are unknown, not malformed evidence.
        ensure_usage(usage_evidence("responses",{"input_tokens":1,"output_tokens":2,"input_tokens_details":None}),{})

    def test_usage_counter_and_bound_diagnostics(self):
        target={"tokens":32,"cache_write":True}
        missing=usage_evidence("responses",{"input_tokens":100,"output_tokens":10})
        with self.assertRaisesRegex(MatrixError,"cache_write_aggregate_missing"):
            ensure_usage(missing,target)
        present=usage_evidence("responses",{"input_tokens":100,"output_tokens":38,
                              "input_tokens_details":{"cache_write_tokens":0}})
        self.assertTrue(present["cache_write_present"])
        with self.assertRaisesRegex(MatrixError,"output_tokens_above_requested_bound"):
            ensure_usage(present,target)
        with self.assertRaisesRegex(MatrixError,"missing_usage_fields"):
            ensure_usage(usage_evidence("chat",{}),{"tokens":32})
        self.assertEqual(usage_evidence("gemini",{"promptTokenCount":1,
                         "candidatesTokenCount":2,"thoughtsTokenCount":3})["usage_output_tokens"],5)

if __name__=="__main__":
    unittest.main()
