"""Exercise the actual CLI with a local, fixed Responses API fixture.
Run on the Windows host. No production prompt, account or model is used.
"""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

from dev_bridge import Codex
from verify_devlink import EXE, build, peer

PROMPT = "Reply with the fixture marker"
MARKER = "DeadOS local test response"


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/v1/responses":
            self.send_error(404)
            return
        data = self.rfile.read(int(self.headers["Content-Length"]))
        if PROMPT.encode() not in data:
            self.send_error(400)
            return
        self.server.calls += 1
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        message = {"type": "message", "id": "msg_local", "role": "assistant", "status": "completed",
                   "content": [{"type": "output_text", "text": MARKER, "annotations": []}]}
        response = {"id": "resp_local", "object": "response", "model": "fixture",
                    "status": "completed", "output": [message]}
        for index, event in enumerate([
            {"type": "response.created", "response": dict(response, output=[], status="in_progress")},
            {"type": "response.output_item.added", "output_index": 0, "item": dict(message, content=[])},
            {"type": "response.output_text.delta", "item_id": message["id"], "output_index": 0,
             "content_index": 0, "delta": MARKER},
            {"type": "response.output_item.done", "output_index": 0, "item": message},
            {"type": "response.completed", "response": response},
        ]):
            event["sequence_number"] = index
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())


def main():
    if os.name != "nt":
        raise RuntimeError("Run on Windows")
    build()
    with tempfile.TemporaryDirectory() as work, HTTPServer(("127.0.0.1", 0), Fixture) as service:
        folder = Path(work)
        home = folder / "codex"
        home.mkdir()
        (home / "config.toml").write_text(f"""
model_provider = "fixture"
model = "fixture"
check_for_update_on_startup = false
[model_providers.fixture]
name = "Local fixture"
base_url = "http://127.0.0.1:{service.server_port}/v1"
wire_api = "responses"
requires_openai_auth = false
""", encoding="ascii")
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "PATH", "TEMP", "TMP", "SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "SYSTEMDRIVE"}}
        env.update(CODEX_HOME=str(home), USERPROFILE=str(folder), HOME=str(folder))
        service.calls = 0
        worker = threading.Thread(target=service.serve_forever, daemon=True)
        worker.start()
        try:
            with Codex(work=folder, environment=env) as server:
                with peer(folder, False, server, rejected=True):
                    result = subprocess.run([folder / EXE.name, "ask", *PROMPT.split()],
                                            capture_output=True, timeout=30, text=True)
                    if result.returncode != 20104 or service.calls or server.thread is not None:
                        raise RuntimeError("Disabled prompts reached the provider")
                print("Verified default prompt denial")
                with peer(folder, False, server, allow_ask=True):
                    result = subprocess.run([folder / EXE.name, "ask", *PROMPT.split()],
                                            capture_output=True, timeout=60, text=True)
                    if result.returncode or result.stdout.strip() != MARKER or service.calls != 1:
                        raise RuntimeError(f"Local turn failed, status {result.returncode}, calls {service.calls}")
                print("Verified", server.agent, "with the local Responses fixture")
        finally:
            service.shutdown()
            worker.join(3)


if __name__ == "__main__":
    main()
