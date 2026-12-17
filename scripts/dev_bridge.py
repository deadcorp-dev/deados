"""Opt-in paired development bridge. Bind only the explicitly selected host.
No network shell, arbitrary path operations or account/token APIs.
"""
import argparse
import ipaddress
import json
import os
from pathlib import Path
import queue
import secrets
import shutil
import socket
import ssl
import subprocess
import threading
import time

MAX = 4095
ROOT = Path(__file__).resolve().parents[1]


def context(key):
    if not getattr(ssl, "HAS_PSK", False) or ssl.OPENSSL_VERSION_INFO[0] != 3:
        raise RuntimeError("Requires Python 3.13+ with OpenSSL 3 PSK support")
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.minimum_version = ctx.maximum_version = ssl.TLSVersion.TLSv1_3
    ctx.options |= 1 << 10  # OpenSSL 3 ssl.h SSL_OP_ALLOW_NO_DHE_KEX
    ctx.num_tickets = 0
    ctx.set_psk_server_callback(lambda identity: key if identity == "deados" else b"")
    return ctx


class Codex:
    """One local app-server over stdio. Only user-initiated read-only turns."""
    def __init__(self, *, work=ROOT, environment=None):
        self.work = work
        self.environment = environment
        self.events = queue.Queue(maxsize=256)
        self.thread = None
        self.sequence = 0
        self.process = None

    def __enter__(self):
        exe = shutil.which("codex.exe") or shutil.which("codex")
        if not exe:
            raise RuntimeError("Codex CLI is required on the host")
        self.process = subprocess.Popen([exe, "app-server", "--stdio"], cwd=self.work, env=self.environment,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
                                        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        threading.Thread(target=self._read, daemon=True).start()
        try:
            result = self.request("initialize", {"clientInfo": {
                "name": "deados_dev", "title": "DeadOS", "version": "1.0"}})
            self.send({"method": "initialized"})
            # Keep machine paths and account metadata out of the guest.
            if not isinstance(result.get("userAgent"), str):
                raise RuntimeError("No app-server identification")
            self.agent = result["userAgent"].split(" ")[0][:80]
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *_):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=4)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait(timeout=8)
        self.process.stdout.close()

    def _read(self):
        try:
            for line in self.process.stdout:
                self.events.put(json.loads(line))
        finally:
            self.events.put(None)

    def send(self, value):
        self.process.stdin.write(json.dumps(value) + "\n")
        self.process.stdin.flush()

    def event(self, deadline):
        while True:
            try:
                event = self.events.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise TimeoutError("App-server timeout") from None
            if event is None:
                raise RuntimeError("App-server closed")
            if "id" in event and "method" in event:
                self.send({"id": event["id"], "error": {"code": -32601, "message": "Unsupported"}})
                continue
            return event

    def request(self, method, params):
        self.sequence += 1
        self.send({"method": method, "id": self.sequence, "params": params})
        deadline = time.monotonic() + 30
        while True:
            event = self.event(deadline)
            if event.get("id") == self.sequence:
                if "error" in event:
                    raise RuntimeError(f"App-server rejected {method}")
                return event["result"]

    def ask(self, prompt):
        if not self.thread:
            result = self.request("thread/start", {
                "sandbox": "read-only", "approvalPolicy": "never", "ephemeral": True})
            self.thread = result["thread"]["id"]
        result = self.request("turn/start", {"threadId": self.thread,
                              "input": [{"type": "text", "text": prompt, "text_elements": []}]})
        turn = result["turn"]["id"]
        messages = []
        deadline = time.monotonic() + 180
        while True:
            event = self.event(deadline)
            params = event.get("params", {})
            if params.get("threadId") != self.thread:
                continue
            if event.get("method") == "item/completed" and params.get("turnId") == turn:
                item = params["item"]
                if item.get("type") == "agentMessage":
                    messages.append(item["text"])
            if event.get("method") == "turn/completed" and params["turn"]["id"] == turn:
                if params["turn"]["status"] != "completed" or not messages:
                    raise RuntimeError("Codex turn failed")
                return "\n".join(messages).encode()


def exact(tls, count):
    data = bytearray()
    while len(data) < count:
        part = tls.recv(count-len(data))
        if not part:
            raise EOFError("Short request")
        data.extend(part)
    return bytes(data)


def handle(tls, server, *, source=None, inbox=None, allow_ask=False):
    if tls.version() != "TLSv1.3" or tls.cipher()[0] != "TLS_AES_128_GCM_SHA256":
        raise RuntimeError("Unexpected TLS version or cipher")
    n = int.from_bytes(exact(tls, 2), "big")
    if not 1 <= n <= MAX:
        raise ValueError("Invalid request length")
    command = exact(tls, n)
    status = 0
    try:
        if command == b"status":
            reply = b"Codex ready " + server.agent.encode("ascii")
        elif command == b"fetch" and source:
            with source.open("rb") as file:
                reply = file.read(MAX + 1)
        elif command.startswith(b"log ") and inbox:
            with (inbox / ("build-" + secrets.token_hex(8) + ".log")).open("xb") as file:
                file.write(command[4:])
            reply = b"Log received"
        elif allow_ask and command.startswith(b"ask ") and command[4:].strip():
            reply = server.ask(command[4:].decode("utf-8"))
        else:
            raise ValueError("Unsupported or disabled request")
        if len(reply) > MAX:
            status, reply = 1, b"Reply exceeds 4095 bytes"
    except (OSError, RuntimeError, ValueError):
        status, reply = 1, b"Request failed or disabled. Check the bridge on the host."
    tls.sendall(bytes([status]) + reply)
    if tls.recv(1) != b"":
        raise RuntimeError("Missing authenticated close")
    return status


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", type=ipaddress.IPv4Address, required=True)
    parser.add_argument("--port", type=int, default=38441)
    parser.add_argument("--pair", type=Path, required=True, help="Local private link.bin")
    parser.add_argument("--source", type=Path, help="One source file to offer to the guest")
    parser.add_argument("--inbox", type=Path, help="Existing directory for new build logs")
    parser.add_argument("--allow-ask", action="store_true", help="Enable prompts from the paired guest")
    args = parser.parse_args()
    if args.bind.is_unspecified or args.bind.is_multicast or not args.bind.is_private:
        parser.error("Choose a specific private IPv4 address")
    if not 1 <= args.port <= 65535:
        parser.error("Invalid port")
    if args.source and not args.source.is_file() or args.inbox and not args.inbox.is_dir():
        parser.error("Missing source or inbox")
    prefix = args.port.to_bytes(2, "big") + args.bind.packed
    with socket.socket() as listener:
        listener.bind((str(args.bind), args.port))
        if not args.pair.exists():
            with os.fdopen(os.open(args.pair, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as file:
                file.write(prefix + secrets.token_bytes(32))
        config = args.pair.read_bytes()
        if len(config) != 38 or config[:6] != prefix or config[6:] == bytes(32):
            parser.error("Pairing file does not match this endpoint")
        ctx = context(config[6:])
        with Codex() as server:
            listener.listen(1)
            print(f"Paired bridge on {args.bind} port {args.port}, {server.agent}", flush=True)
            while True:
                conn, _ = listener.accept()
                with conn:
                    conn.settimeout(30)
                    try:
                        with ctx.wrap_socket(conn, server_side=True, suppress_ragged_eofs=False) as tls:
                            status = handle(tls, server, source=args.source, inbox=args.inbox,
                                            allow_ask=args.allow_ask)
                            print("Request failed" if status else "Request complete", flush=True)
                    except (OSError, ValueError, EOFError, RuntimeError) as error:
                        print("Connection ended", type(error).__name__, flush=True)


if __name__ == "__main__":
    main()
