import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from live_matrix import Client, MatrixError, error_details, parse_sse, stream_answer, tool_history, validate_targets, valid_base, run, usage_evidence, ensure_usage


def frames(*objects):
    return parse_sse([line for obj in objects for line in [
        b"data: " + (obj.encode() if isinstance(obj, str) else json.dumps(obj).encode()) + b"\r\n", b"\r\n"]])


class MatrixTests(unittest.TestCase):
    def test_four_protocol_streams(self):
        inputs = {
            "chat": ({"choices":[{"delta":{"content":"中文"},"finish_reason":"stop"}]}, {"choices":[],"usage":{}}, "[DONE]"),
            "responses": ({"type":"response.output_text.delta","delta":"中文"},{"type":"response.completed","response":{"usage":{}}}),
            "anthropic": ({"type":"message_start","message":{"usage":{}}},{"type":"content_block_delta","delta":{"text":"中文"}},{"type":"message_stop"}),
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
                    return {"output":[{"type":"function_call","id":"item-id","call_id":"call-id","name":"matrix_echo","arguments":json.dumps({"value":marker})}],"usage":{"input_tokens":5,"output_tokens":4}},{"http":200}
                if any(i.get("type")=="function_call_output" for i in messages):
                    self_history = messages[-1]
                    if self_history["call_id"] != "call-id":
                        raise MatrixError("wrong_history")
                return {"output":[{"type":"message","id":"received-message","role":"assistant","content":[{"type":"output_text","text":marker}]}],"usage":{"input_tokens":5,"output_tokens":4}},{"http":200}
        client=SyntheticClient()
        results=run(client,[{"model":"m","protocol":"responses","fields":True,"tools":True}])
        self.assertEqual(results["summary"]["fail"],0)
        self.assertEqual(results["summary"]["blocked"],0)
        self.assertEqual(results["requests"],11)
        self.assertEqual(client.calls[1]["input"][1]["id"],"received-message")
        self.assertEqual(len(client.calls[2]["input"]),5)
        self.assertEqual(client.calls[-1]["input"][-1]["call_id"],"call-id")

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
