"""GitHub's releases page on this computer, as far as BAE sees of it when it looks for a new version.

For update_itself.py here and in tools/mac. BAE has to be compiled for it, with BAE_UPDATE_RELEASES
set to RELEASES and BAE_UPDATE_KEY to the key the packages are signed with (`cargo xtask update-key`,
`cargo xtask sign`).
"""

import http.server
import os
import re
import threading
import time

PORT = 8123
RELEASES = f"http://127.0.0.1:{PORT}/releases"
# Bytes a second, so that there is something to see of the download.
SPEED = 12_000_000


class Page(http.server.BaseHTTPRequestHandler):
    """The releases page. `latest`: the version it names; `packages`: file by name."""

    latest = "0.0.1"
    packages = {}
    asked = []

    def log_message(self, *_):
        pass

    def do_HEAD(self):
        self.asked.append((self.path, dict(self.headers)))
        self.send_response(302)
        self.send_header("Location", f"{RELEASES}/tag/v{self.latest}")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        self.asked.append((self.path, dict(self.headers)))
        file = self.packages.get(self.path.rsplit("/", 1)[-1])
        if not file:
            self.send_error(404)
            return
        size = os.path.getsize(file)
        begin = int((re.match(r"bytes=(\d+)-", self.headers.get("Range", "")) or [0, 0])[1])
        self.send_response(206 if begin else 200)
        if begin:
            self.send_header("Content-Range", f"bytes {begin}-{size - 1}/{size}")
        self.send_header("Content-Length", str(size - begin))
        self.end_headers()
        with open(file, "rb") as package:
            package.seek(begin)
            while part := package.read(SPEED // 10):
                self.wfile.write(part)
                time.sleep(0.1 if size > 1_000_000 else 0)


def publish(package):
    version = re.search(r"-(\d+\.\d+\.\d+)-", os.path.basename(package))[1]
    for file in (package, package + ".sig"):
        Page.packages[os.path.basename(file)] = file
    Page.latest = version
    return version


def serve():
    page = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Page)
    threading.Thread(target=page.serve_forever, daemon=True).start()
