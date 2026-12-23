#!/usr/bin/env python3
"""
steam-relay UDP Echo Probe Daemon (SRPB v1)

Lightweight zero-dependency UDP echo responder for measuring real UDP RTT
(P50/P95), RFC 3550 jitter, and packet loss.

Wire format (little-endian, minimum 24 bytes, standard 64 bytes):
  0..4   : magic      = b"SRPB"
  4..8   : seq        = uint32
  8..16  : client_us  = uint64 (client send timestamp in microseconds)
  16..24 : server_us  = uint64 (filled by server on echo)
  24..N  : padding    = echoed verbatim

By default binds loopback 127.0.0.1:27999 so it can be exposed purely through
existing frps SUDP (proxy name `sr-probe-echo`) without opening any new public
UDP ports on the cloud firewall.
"""

import argparse
import os
import signal
import socket
import struct
import sys
import time

MAGIC = b"SRPB"
HEADER_FMT = "<4sIQQ"
HEADER_SIZE = struct.calcsize(HEADER_FMT)


def run_server(host: str, port: int, ipv6: bool = False) -> None:
    family = socket.AF_INET6 if ipv6 else socket.AF_INET
    sock = socket.socket(family, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    if ipv6:
        try:
            sock.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0)
        except OSError:
            pass
    sock.bind((host, port))
    sock.settimeout(1.0)

    running = True

    def handle_signal(signum, _frame):
        nonlocal running
        print(f"[sr-echo] received signal {signum}, shutting down...", flush=True)
        running = False

    signal.signal(signal.SIGTERM, handle_signal)
    signal.signal(signal.SIGINT, handle_signal)

    print(f"[sr-echo] listening UDP on {host}:{port} (ipv6={ipv6})", flush=True)

    count = 0
    while running:
        try:
            data, addr = sock.recvfrom(2048)
        except socket.timeout:
            continue
        except OSError as exc:
            if not running:
                break
            print(f"[sr-echo] recv error: {exc}", file=sys.stderr, flush=True)
            continue

        if len(data) < HEADER_SIZE or data[:4] != MAGIC:
            continue

        magic, seq, client_us, _ = struct.unpack_from(HEADER_FMT, data, 0)
        server_us = time.time_ns() // 1000
        reply = struct.pack(HEADER_FMT, magic, seq, client_us, server_us) + data[HEADER_SIZE:]
        try:
            sock.sendto(reply, addr)
            count += 1
            if count % 500 == 0:
                print(f"[sr-echo] served {count} probe packets", flush=True)
        except OSError as exc:
            print(f"[sr-echo] send error to {addr}: {exc}", file=sys.stderr, flush=True)

    sock.close()
    print(f"[sr-echo] stopped cleanly after {count} packets", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description="steam-relay UDP Echo Probe Server")
    parser.add_argument("--host", default=os.environ.get("SR_ECHO_HOST", "127.0.0.1"))
    parser.add_argument("--port", type=int, default=int(os.environ.get("SR_ECHO_PORT", "27999")))
    parser.add_argument("--ipv6", action="store_true", help="Bind AF_INET6 socket")
    args = parser.parse_args()
    run_server(args.host, args.port, args.ipv6)


if __name__ == "__main__":
    main()
