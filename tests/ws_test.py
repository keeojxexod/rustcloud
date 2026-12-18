#!/usr/bin/env python3
"""notify_push websocket test: handshake, authentication (2 text frames),
receiving "authenticated" and the "notify_file" push when files change on the server.
Run: python tests/ws_test.py [BASE_HOST]  (default 127.0.0.1:8080)
"""
import base64
import os
import socket
import struct
import sys
import time

HOST, PORT = (sys.argv[1] if len(sys.argv) > 1 else "127.0.0.1:8080").split(":")
PORT = int(PORT)
USER, PASSWORD = "demo", "@8F8hy234!!!"


def ws_connect(path):
    s = socket.create_connection((HOST, PORT), timeout=10)
    key = base64.b64encode(os.urandom(16)).decode()
    req = (
        f"GET {path} HTTP/1.1\r\n"
        f"Host: {HOST}:{PORT}\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {key}\r\n"
        "Sec-WebSocket-Version: 13\r\n\r\n"
    )
    s.sendall(req.encode())
    resp = b""
    while b"\r\n\r\n" not in resp:
        resp += s.recv(4096)
    status = resp.split(b"\r\n", 1)[0].decode()
    assert " 101 " in status, f"handshake failed: {status}"
    return s


def send_text(s, text):
    payload = text.encode()
    mask = os.urandom(4)
    header = bytes([0x81])
    n = len(payload)
    if n < 126:
        header += bytes([0x80 | n])
    elif n < 65536:
        header += bytes([0x80 | 126]) + struct.pack(">H", n)
    else:
        header += bytes([0x80 | 127]) + struct.pack(">Q", n)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    s.sendall(header + mask + masked)


def recv_text(s, timeout=10):
    s.settimeout(timeout)
    def read_exact(n):
        data = b""
        while len(data) < n:
            chunk = s.recv(n - len(data))
            if not chunk:
                raise ConnectionError("closed")
            data += chunk
        return data
    b1, b2 = read_exact(2)
    opcode = b1 & 0x0F
    n = b2 & 0x7F
    if n == 126:
        n = struct.unpack(">H", read_exact(2))[0]
    elif n == 127:
        n = struct.unpack(">Q", read_exact(8))[0]
    payload = read_exact(n)
    return ("text" if opcode == 1 else f"op{opcode}", payload.decode(errors="replace"))


def main():
    # 1. Connection and authentication
    s = ws_connect("/ws")
    send_text(s, USER)
    send_text(s, PASSWORD)
    kind, msg = recv_text(s)
    print("received:", msg)
    assert msg == "authenticated", f"ожидали authenticated, получили {msg!r}"

    # 2. Change a file in storage — wait for the "notify_file" push
    marker = f"push-test-{int(time.time())}.txt"
    path = os.path.join(os.path.dirname(__file__), "..", "data", "demo", marker)
    with open(path, "w") as f:
        f.write("push\n")
    try:
        kind, msg = recv_text(s, timeout=10)
        print("push received:", msg)
        assert msg == "notify_file", f"ожидали notify_file, получили {msg!r}"
    finally:
        os.remove(path)

    s.close()
    print("WS TEST PASSED")


if __name__ == "__main__":
    main()
