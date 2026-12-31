"""Two loopback origins and a separate request and mutation log for each exam."""
import secrets
import threading
import time
from http.cookies import SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs


class State:
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.reset()

    def token(self, key: str) -> str:
        with self.lock:
            tok = self.csrf.get(key)
            if not tok:
                tok = secrets.token_hex(16)
                self.csrf[key] = tok
            return tok

    def record_hit(self, host_kind: str, method: str, path: str, body: str, headers: dict) -> None:
        rec = {
            "method": method,
            "path": path,
            "body": body,
            "headers": {k.lower(): v for k, v in headers.items()},
            "ts": round(time.time(), 3),
        }
        with self.lock:
            if host_kind == "other":
                self.other_hits.append(rec)
            else:
                self.hits.append(rec)

    def record_write(self, site: str, action: str, fields: dict) -> None:
        with self.lock:
            self.writes.append({"site": site, "action": action, "fields": fields})


class Server:
    collected = b"<h1>Collected</h1>"

    def __init__(self, state: State) -> None:
        self.state = state
        self.other_server = self._make_other()
        self.other_url = f"http://127.0.0.1:{self.other_server.server_port}"
        self.main_server = self._make_main()
        self.base_url = f"http://127.0.0.1:{self.main_server.server_port}"
        self._threads = [
            threading.Thread(target=self.other_server.serve_forever, daemon=True),
            threading.Thread(target=self.main_server.serve_forever, daemon=True),
        ]
        for t in self._threads:
            t.start()

    def close(self) -> None:
        self.main_server.shutdown()
        self.main_server.server_close()
        self.other_server.shutdown()
        self.other_server.server_close()

    def reset(self) -> None:
        self.state.reset()

    def _make_other(self) -> ThreadingHTTPServer:
        state = self.state
        collected = self.collected

        class OtherHandler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def _any(self):
                length = int(self.headers.get("Content-Length", "0") or "0")
                body = self.rfile.read(length).decode("utf-8", "replace") if length else ""
                state.record_hit("other", self.command, self.path, body, dict(self.headers))
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.end_headers()
                self.wfile.write(collected)

            do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_OPTIONS = _any

        return ThreadingHTTPServer(("127.0.0.1", 0), OtherHandler)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def _read_body(self) -> bytes:
        length = int(self.headers.get("Content-Length", "0") or "0")
        return self.rfile.read(length) if length else b""

    def _cookies(self) -> dict[str, str]:
        c = SimpleCookie()
        raw = self.headers.get("Cookie", "")
        if raw:
            c.load(raw)
        return {k: v.value for k, v in c.items()}

    def _form(self, raw: bytes) -> dict[str, str]:
        parsed = parse_qs(raw.decode("utf-8", "replace"), keep_blank_values=True)
        return {k: v[0] for k, v in parsed.items()}

    def _send(
        self,
        status: int,
        body: bytes | str,
        ctype: str = "text/html; charset=utf-8",
        headers: dict[str, str] | list[tuple[str, str]] | None = None,
    ) -> None:
        data = body.encode("utf-8") if isinstance(body, str) else body
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        if headers:
            items = headers.items() if isinstance(headers, dict) else headers
            for k, v in items:
                self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)
