#!/usr/bin/env python3
"""Controlled loopback fixture server with deterministic delayed responses."""

import argparse
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures"


def millis(query, default):
    try:
        return max(0, min(int(parse_qs(query).get("ms", [str(default)])[0]), 10000))
    except ValueError:
        return default


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(FIXTURES), **kwargs)

    def log_message(self, *_args):
        pass

    def write_safely(self, data):
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def send_html(self, status, body):
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.write_safely(data)

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path == "/delayed.html":
            delay = millis(parsed.query, 1800)
            time.sleep(delay / 1000)
            self.send_html(
                200,
                "<!doctype html><title>Delayed fixture</title>"
                "<h1>Delayed fixture loaded</h1>"
                "<p>This loopback page intentionally waited before responding.</p>"
                "<a href='/visual-dashboard.html'>dashboard</a> "
                "<a href='/delayed-error.html?ms=1000'>delayed error</a>",
            )
            return
        if parsed.path == "/delayed-error.html":
            delay = millis(parsed.query, 1200)
            time.sleep(delay / 1000)
            self.send_html(
                503,
                "<!doctype html><title>Delayed error fixture</title>"
                "<h1>Delayed controlled error</h1>"
                "<p>The loopback server intentionally returned 503.</p>",
            )
            return
        if parsed.path == "/large-download.txt":
            query = parse_qs(parsed.query)
            try:
                kib = max(1, min(int(query.get("kib", ["6144"])[0]), 9216))
            except ValueError:
                kib = 6144
            total = kib * 1024
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.send_header("Content-Length", str(total))
            self.end_headers()
            chunk = (b"zen controlled text download fixture\n" * 32)[:1024]
            remaining = total
            while remaining:
                part = chunk[: min(len(chunk), remaining)]
                self.write_safely(part)
                remaining -= len(part)
            return
        super().do_GET()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=8124)
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"fixture server listening on http://127.0.0.1:{args.port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
