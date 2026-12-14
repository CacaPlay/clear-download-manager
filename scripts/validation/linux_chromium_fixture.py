"""Private browser-only HTTPS fixture; no system trust or resolver changes."""
import base64
from contextlib import contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import ssl
import subprocess
from threading import Event, Thread
from time import time_ns
from urllib.parse import urlsplit


@contextmanager
def paced_browser_fixture(work, url, data):
    target = urlsplit(url)
    if (target.scheme, target.netloc, target.query, target.fragment) != (
        "https", "raw.githubusercontent.com", "", "",
    ) or not target.path.endswith(".torrent") or len(data) < 2:
        raise ValueError("Expected the exact immutable torrent fixture.")

    cert, key = work / "browser-fixture.cert.pem", work / "browser-fixture.key.pem"
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
         "-subj", f"/CN={target.hostname}", "-addext", f"subjectAltName=DNS:{target.hostname}",
         "-keyout", str(key), "-out", str(cert)], check=True, timeout=10,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    pub = subprocess.check_output(["openssl", "x509", "-in", cert, "-pubkey", "-noout"], timeout=5)
    der = subprocess.check_output(["openssl", "pkey", "-pubin", "-outform", "DER"], input=pub, timeout=5)
    pin = base64.b64encode(hashlib.sha256(der).digest()).decode("ascii")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    cert.unlink()
    key.unlink()

    stop = Event()
    release_fallback = Event()
    review_started, fallback_started = Event(), Event()
    review = target.path
    fallback = review + "?cdm-browser-fallback=1"
    evidence = []

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_args):
            pass

        def do_GET(self):
            if self.headers.get("Host") not in (target.hostname, f"{target.hostname}:443") or self.path not in (review, fallback):
                self.send_error(404)
                return
            is_review = self.path == review
            label = "review" if is_review else "fallback"
            self.send_response(200)
            self.send_header("Content-Type", "application/x-bittorrent")
            self.send_header("Content-Disposition", 'attachment; filename="cdm-two-files.torrent"')
            self.send_header("Content-Length", str(len(data)))
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()
            try:
                self.wfile.write(data[:-1])
                self.wfile.flush()
                evidence.append({"fixture": label, "event": "prefix-sent", "at": time_ns() // 1_000_000})
                (review_started if is_review else fallback_started).set()
                if is_review:
                    stop.wait(45)  # Never send the final byte of the canceled browser copy.
                elif release_fallback.wait(45) and not stop.is_set():
                    self.wfile.write(data[-1:])
                    self.wfile.flush()
                    evidence.append({"fixture": label, "event": "final-byte-sent", "at": time_ns() // 1_000_000})
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.socket = tls.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield {
                "flags": [f"--host-resolver-rules=MAP {target.hostname} 127.0.0.1:{server.server_port}",
                          f"--ignore-certificate-errors-spki-list={pin}", "--no-proxy-server", "--disable-quic"],
                "review_started": review_started, "fallback_started": fallback_started,
                "release_fallback": release_fallback, "evidence": evidence, "port": server.server_port,
            }
        finally:
            stop.set()
            release_fallback.set()
            server.shutdown()
            thread.join(timeout=5)
