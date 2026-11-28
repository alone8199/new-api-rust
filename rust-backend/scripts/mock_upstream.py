#!/usr/bin/env python3
"""极简 OpenAI 兼容上游桩，用于端到端冒烟测试。

- POST /v1/chat/completions：非流式返回标准 JSON；`stream=true` 时返回 3 个 SSE 分片 + [DONE]
- 记录收到的 Authorization / 模型名，供断言渠道 Key 注入与 model_mapping 生效
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CALLS = []


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path == "/__calls":
            body = json.dumps(CALLS).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_error(404)

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        raw = self.rfile.read(n)
        try:
            req = json.loads(raw)
        except Exception:
            req = {}
        CALLS.append(
            {
                "path": self.path,
                "auth": self.headers.get("Authorization", ""),
                "model": req.get("model"),
                "stream": bool(req.get("stream")),
            }
        )

        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return

        if req.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            chunks = [
                {"id": "chatcmpl-stream", "object": "chat.completion.chunk", "model": req.get("model"),
                 "choices": [{"index": 0, "delta": {"role": "assistant", "content": ""}, "finish_reason": None}]},
                {"id": "chatcmpl-stream", "object": "chat.completion.chunk", "model": req.get("model"),
                 "choices": [{"index": 0, "delta": {"content": "Hello"}, "finish_reason": None}]},
                {"id": "chatcmpl-stream", "object": "chat.completion.chunk", "model": req.get("model"),
                 "choices": [{"index": 0, "delta": {"content": ", world!"}, "finish_reason": "stop"}],
                 "usage": {"prompt_tokens": 9, "completion_tokens": 4, "total_tokens": 13}},
            ]
            for c in chunks:
                payload = f"data: {json.dumps(c)}\n\n".encode()
                self.wfile.write(f"{len(payload):X}\r\n".encode() + payload + b"\r\n")
                self.wfile.flush()
            done = b"data: [DONE]\n\n"
            self.wfile.write(f"{len(done):X}\r\n".encode() + done + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        else:
            body = json.dumps(
                {
                    "id": "chatcmpl-mock",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": req.get("model"),
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": "pong"},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {"prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14},
                }
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4100
    ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
