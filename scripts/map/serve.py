"""Serve a directory over HTTP with CORS, so the viewer on another port can fetch a .map from it.

    py -3 scripts/map/serve.py DIR PORT
"""
import functools
import sys
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer


class Cors(SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_OPTIONS(self):
        self.send_response(204)
        self.send_header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
        self.send_header("Access-Control-Allow-Headers", "*")
        self.end_headers()


def main():
    directory, port = sys.argv[1], int(sys.argv[2])
    server = ThreadingHTTPServer(("127.0.0.1", port), functools.partial(Cors, directory=directory))
    print(f"serving {directory} at http://localhost:{port}/", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
