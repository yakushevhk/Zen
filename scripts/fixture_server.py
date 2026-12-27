#!/usr/bin/env python3
"""Controlled loopback fixture server with deterministic delayed responses."""

import argparse
import json
import threading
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

    def record_context_event(self, event):
        state_file = getattr(self.server, "context_state_file", None)
        if not state_file:
            return
        query = parse_qs(urlparse(self.path).query)
        row = {
            "event": event,
            "time": time.time(),
            "path": urlparse(self.path).path,
            "context": query.get("context", [""])[0],
            "mode": query.get("mode", [""])[0],
            "local": query.get("local", [""])[0],
            "cookie": query.get("cookie", [""])[0],
            "idb": query.get("idb", [""])[0],
            "cache": query.get("cache", [""])[0],
        }
        with self.server.context_lock:
            with open(state_file, "a", encoding="utf-8") as output:
                output.write(json.dumps(row, sort_keys=True) + "\n")

    def context_page(self, mode):
        write = mode == "write"
        title = "Context write fixture" if write else "Context read fixture"
        write_line = "localStorage.setItem('zen-context',context);" if write else ""
        idb_write = "store.put(context,'zen-context');" if write else "void store;"
        idb_read = (
            "var request=store.get('zen-context');"
            "request.onsuccess=function(){beacon(request.result===undefined?null:request.result)};"
            "request.onerror=function(){beacon('error')};"
            if not write
            else "transaction.oncomplete=function(){beacon('yes')};transaction.onerror=function(){beacon('error')};"
        )
        return f"""<!doctype html><title>{title}</title>
<h1>{title}</h1><p>controlled loopback contextual identity probe</p>
<script>
var context=new URLSearchParams(location.search).get('context')||'unknown';
{write_line}
var finished=false;
function q(value){{return encodeURIComponent(value===null||value===undefined?'null':String(value))}}
function beacon(idb){{if(finished)return;finished=true;var img=new Image();img.src='/context-beacon?mode={mode}&context='+q(context)+'&local='+q(localStorage.getItem('zen-context'))+'&cookie='+q(document.cookie)+'&idb='+q(idb)+'&cache='+q(cacheToken)}}
function useDatabase(db){{try{{var transaction=db.transaction('kv','readwrite');var store=transaction.objectStore('kv');{idb_write}{idb_read}}}catch(error){{beacon('error')}}}}
function openDatabase(){{if(!window.indexedDB){{beacon('unsupported');return}}try{{var request=indexedDB.open('zen-context-db',1);request.onupgradeneeded=function(event){{event.target.result.createObjectStore('kv')}};request.onsuccess=function(event){{useDatabase(event.target.result)}};request.onerror=function(){{beacon('error')}}}}catch(error){{beacon('error')}}}}
var cacheToken='unfetched';
function start(){{fetch('/context-cache.txt',{{cache:'default'}}).then(function(response){{return response.text()}}).then(function(text){{cacheToken=text.trim()}}).catch(function(){{cacheToken='error'}}).finally(function(){{openDatabase();setTimeout(function(){{beacon('timeout')}},1500)}})}}
start();
</script>"""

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
        if parsed.path == "/context-write.html":
            body = self.context_page("write")
            data = body.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            context = parse_qs(parsed.query).get("context", ["unknown"])[0]
            self.send_header("Set-Cookie", f"zen_context_server={context}; Max-Age=3600; SameSite=Lax")
            self.end_headers()
            self.write_safely(data)
            return
        if parsed.path == "/context-read.html":
            self.send_html(200, self.context_page("read"))
            return
        if parsed.path == "/context-cache.txt":
            self.record_context_event("cache")
            with self.server.context_lock:
                self.server.context_cache_counter += 1
                token = f"cache-token-{self.server.context_cache_counter}"
            body = (token + "\n").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.send_header("Cache-Control", "public, max-age=3600")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.write_safely(body)
            return
        if parsed.path == "/context-beacon":
            self.record_context_event("beacon")
            self.send_response(204)
            self.send_header("Content-Length", "0")
            self.end_headers()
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
    parser.add_argument("--context-state-file")
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    server.context_state_file = args.context_state_file
    server.context_lock = threading.Lock()
    server.context_cache_counter = 0
    print(f"fixture server listening on http://127.0.0.1:{args.port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
