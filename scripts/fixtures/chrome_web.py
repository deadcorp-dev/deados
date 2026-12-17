"""One connection from the restricted Chrome test VM, over QEMU guestfwd.

Only fetch the two historical pages reviewed for this test. Never forward
guest headers or use the guest-supplied request target as a network address.
An upstream change or outage fails the test. There is no local page copy.
"""
import hashlib
import http.client
from pathlib import Path
import signal
import sys
import time

HOST = "info.cern.ch"
PAGES = {
    "/": "bc11566aa5572b5a79aba58917d78dad416d64041a82d7b5d0ff7e52c37a4540",
    "/hypertext/WWW/TheProject.html": "d78ac003f36a0ed898bcda19b10daaf5a928a250014fbb4a1daa823ef4e6b71b",
}


def reply(status, body=b""):
    headers = (f"HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: text/html\r\n"
               f"Cache-Control: no-store\r\nContent-Length: {len(body)}\r\n\r\n")
    sys.stdout.buffer.write(headers.encode("ascii") + body)
    sys.stdout.buffer.flush()


def serve():
    signal.alarm(150)
    line = sys.stdin.buffer.readline(4096)
    if not line:
        return
    for _ in range(80):
        header = sys.stdin.buffer.readline(4096)
        if not header or not header.endswith(b"\r\n"):
            return reply("400 Bad Request")
        if header == b"\r\n":
            break
    else:
        return reply("400 Bad Request")
    for path, digest in PAGES.items():
        if line != f"GET http://{HOST}{path} HTTP/1.1\r\n".encode("ascii"):
            continue
        conn = http.client.HTTPConnection(HOST, timeout=10)
        try:
            conn.request("GET", path)
            response = conn.getresponse()
            body = response.read(16384)
            if response.status != 200 or hashlib.sha256(body).hexdigest() != digest:
                return reply("502 Bad Gateway")
            reply("200 OK", body)
            with Path(__file__).with_suffix(".log").open("a") as log:
                print(time.time(), path, response.status, len(body), digest, file=log)
        except (OSError, http.client.HTTPException):
            return reply("502 Bad Gateway")
        finally:
            conn.close()
        return
    reply("403 Forbidden")


if __name__ == "__main__":
    serve()
