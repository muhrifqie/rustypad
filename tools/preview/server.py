"""Serves the browser build of RustyPad: the real program, compiled to WebAssembly, in a local page.

Development only. Build with tools/preview/build.sh, run `python tools/preview/server.py`, open http://localhost:4791.
"""

from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT = 4791
HERE = Path(__file__).resolve().parent
BUILT = HERE.parents[1] / "target/web/page"
HOSTS = {f"localhost:{PORT}", f"127.0.0.1:{PORT}"}
FILES = {
    "/": (HERE / "index.html", "text/html; charset=utf-8"),
    "/rustypad.js": (BUILT / "rustypad.js", "text/javascript"),
    "/rustypad_bg.wasm": (BUILT / "rustypad_bg.wasm", "application/wasm"),
}


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        path, kind = FILES.get(self.path.partition("?")[0], (None, None))
        if self.headers.get("Host") not in HOSTS:
            return self.send_error(403)
        if path is None or not path.exists():
            return self.send_error(404)
        body = path.read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    do_HEAD = do_GET


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
