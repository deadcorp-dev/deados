"""One opaque TCP stream for the isolated Chrome HTTPS test.

QEMU supplies the destination index, never the guest. Keep TLS, hostname
verification and all HTTP processing in Chrome. No listener or host profile.
"""
import os
from pathlib import Path
import select
import signal
import socket
import sys
import time

HOSTS = ("www.microsoft.com", "cdn-dynmedia-1.microsoft.com")


def relay(host):
    signal.alarm(900)
    sent = received = 0
    try:
        # Chrome can preconnect well before the first TLS record.
        data = os.read(0, 65536)
        if not data:
            return
        with socket.create_connection((host, 443), timeout=15) as remote:
            remote.settimeout(180)
            remote.sendall(data)
            sent += len(data)
            while True:
                ready = select.select([0, remote], [], [], 180)[0]
                if not ready:
                    return
                if 0 in ready:
                    data = os.read(0, 65536)
                    if not data:
                        return
                    remote.sendall(data)
                    sent += len(data)
                if remote in ready:
                    data = remote.recv(65536)
                    if not data:
                        return
                    sys.stdout.buffer.write(data)
                    sys.stdout.buffer.flush()
                    received += len(data)
    finally:
        with Path(__file__).with_suffix(".log").open("a") as log:
            print(time.time(), host, sent, received, file=log)


if __name__ == "__main__":
    relay(HOSTS[int(sys.argv[1])])
