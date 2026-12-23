#!/usr/bin/env python3
"""
End-to-end verification script for steam-relay probe on relay.example.com.
Starts a temporary frpc SUDP visitor connecting to existing frps:443 -> sr-probe-echo
and sends 20 SRPB UDP Echo packets to measure P50/P95 RTT, jitter, and packet loss.
"""
import os
import socket
import struct
import subprocess
import tempfile
import time


def main():
    env = {}
    with open("/opt/steam-relay/config/probe.env", "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                env[k] = v

    cfg = (
        'serverAddr = "127.0.0.1"\n'
        'serverPort = 443\n'
        'auth.method = "token"\n'
        f'auth.token = "{env["SR_FRPS_TOKEN"]}"\n\n'
        '[[visitors]]\n'
        'name = "sr-probe-visitor-verify"\n'
        'type = "sudp"\n'
        f'serverName = "{env["SR_PROBE_PROXY_NAME"]}"\n'
        f'secretKey = "{env["SR_PROBE_SECRET_KEY"]}"\n'
        'bindAddr = "127.0.0.1"\n'
        'bindPort = 27998\n'
    )

    with tempfile.NamedTemporaryFile("w", suffix=".toml", delete=False) as tf:
        tf.write(cfg)
        cfg_path = tf.name

    proc = subprocess.Popen(
        ["/opt/steam-relay/bin/frpc", "-c", cfg_path],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    time.sleep(1.2)

    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(1.0)
    rtts = []
    sent = 20
    jitter = 0.0
    prev_rtt = None

    try:
        for seq in range(sent):
            t0 = time.time_ns() // 1000
            pkt = struct.pack("<4sIQQ", b"SRPB", seq, t0, 0) + b"\x00" * 40
            sock.sendto(pkt, ("127.0.0.1", 27998))
            try:
                data, _ = sock.recvfrom(2048)
                t1 = time.time_ns() // 1000
                magic, rseq, rts, _sts = struct.unpack_from("<4sIQQ", data, 0)
                if magic == b"SRPB" and rseq == seq:
                    rtt_ms = (t1 - rts) / 1000.0
                    rtts.append(rtt_ms)
                    if prev_rtt is not None:
                        jitter += (abs(rtt_ms - prev_rtt) - jitter) / 16.0
                    prev_rtt = rtt_ms
            except socket.timeout:
                pass
            time.sleep(0.04)
    finally:
        sock.close()
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
        os.unlink(cfg_path)

    rtts_sorted = sorted(rtts)
    loss = (sent - len(rtts)) * 100.0 / sent
    p50 = rtts_sorted[len(rtts_sorted) // 2] if rtts_sorted else -1.0
    p95 = rtts_sorted[int((len(rtts_sorted) - 1) * 0.95)] if rtts_sorted else -1.0
    print(
        f"SRPB via frp-sudp (relay.example.com:443 -> sr-probe-echo -> 127.0.0.1:27999): "
        f"sent={sent}, recv={len(rtts)}, loss={loss:.1f}%, p50={p50:.2f}ms, p95={p95:.2f}ms, jitter={jitter:.2f}ms"
    )


if __name__ == "__main__":
    main()
