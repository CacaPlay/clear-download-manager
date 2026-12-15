"""Real sidecar on a private loopback web seed. No public trackers or payloads."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import threading
from time import sleep, monotonic
from queue import Empty, Queue
from smoke import benc

BLOCK = 16384
PIECE = 65536
CHECKPOINT = 2 * PIECE
TRANSFER_TIMEOUT = 45
PAYLOAD = hashlib.shake_256(b"CDM loopback build fixture").digest(512 * 1024)
NAME = "test-data.bin"


def sha(payload):
    return hashlib.sha256(payload).digest()


def merkle(nodes):
    while len(nodes) > 1:
        nodes = [sha(a + b) for a, b in zip(nodes[::2], nodes[1::2])]
    return nodes[0]


class Seed(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        self.respond(True)

    def do_HEAD(self):
        self.respond(False)

    def respond(self, body):
        if self.path == "/announce":
            return self.send_error(404)
        if self.path != "/" + NAME:
            return self.send_error(404)
        first, last = 0, len(PAYLOAD) - 1
        if rng := self.headers.get("Range"):
            bounds = re.fullmatch(r"bytes=(\d+)-(\d*)", rng)
            if not bounds:
                return self.send_error(416)
            first, end = bounds.groups()
            first, last = int(first), min(int(end) if end else last, last)
            if first > last:
                return self.send_error(416)
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {first}-{last}/{len(PAYLOAD)}")
        else:
            self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(last - first + 1))
        self.end_headers()
        if not body:
            return
        if requested := getattr(self.server, "requested_gets", None):
            requested.put((first, last))
        # Do not depend on speed limiting or the one-second sidecar progress
        # cadence to leave a mid-transfer window for pause/priority commands.
        release = getattr(self.server, "release_remainder", None)
        try:
            i = first
            while i <= last:
                if release is not None and i >= CHECKPOINT:
                    if not release.wait(timeout=TRANSFER_TIMEOUT):
                        self.close_connection = True
                        return
                    release = None
                end = min(i + BLOCK, last + 1)
                if release is not None:
                    end = min(end, CHECKPOINT)
                self.wfile.write(PAYLOAD[i:end])
                i = end
                self.wfile.flush()
                sleep(.12)
        except (BrokenPipeError, ConnectionAbortedError, ConnectionResetError):
            pass


def fixture(v1, v2, port):
    info = {b"name": NAME.encode(), b"piece length": PIECE, b"private": 1}
    if v1:
        info[b"length"] = len(PAYLOAD)
        info[b"pieces"] = b"".join(hashlib.sha1(PAYLOAD[i:i+PIECE]).digest()
                                   for i in range(0, len(PAYLOAD), PIECE))
    meta = {b"info": info, b"url-list": f"http://127.0.0.1:{port}/{NAME}".encode()}
    if v2:
        layers = [merkle([sha(PAYLOAD[j:j+BLOCK]) for j in range(i, i+PIECE, BLOCK)])
                  for i in range(0, len(PAYLOAD), PIECE)]
        root = merkle(layers)
        info[b"meta version"] = 2
        info[b"file tree"] = {NAME.encode(): {b"": {b"length":len(PAYLOAD), b"pieces root":root}}}
        meta[b"piece layers"] = {root:b"".join(layers)}
    return benc(meta)


def run(exe, request, stop_early=False, test_priority=False, release_remainder=None):
    with subprocess.Popen([exe, "run"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, text=True, encoding="utf-8") as process:
        queue = Queue()
        def read():
            try:
                for row in process.stdout:
                    queue.put(json.loads(row))
            finally:
                queue.put(None)
        thread = threading.Thread(target=read)
        thread.start()
        process.stdin.write(json.dumps(request) + "\n")
        process.stdin.flush()
        deadline = monotonic() + TRANSFER_TIMEOUT
        bytes_done = 0
        priority_sent = False
        saw_pieces = False
        revisions = []
        try:
            while monotonic() < deadline:
                try:
                    event = queue.get(timeout=.5)
                except Empty:
                    continue
                assert event is not None, f"sidecar exited without a terminal event: {process.poll()}"
                assert event["event"] != "error", event
                if event["event"] == "progress":
                    assert not event["seeding"], event
                    bytes_done = event["downloaded_bytes"]
                    assert event.get("phase") in {"metadata", "checking", "receiving", "no_peers", "waiting", "finished"}, event
                    piece_map = event.get("piece_map")
                    assert isinstance(piece_map, str) and set(piece_map) <= {"0", "2"}, event
                    if piece_map:
                        assert len(piece_map) == (len(PAYLOAD) + PIECE - 1) // PIECE, event
                        saw_pieces = saw_pieces or "2" in piece_map
                    if test_priority and not priority_sent and 0 < bytes_done < len(PAYLOAD):
                        process.stdin.write(json.dumps({"command":"set_priorities","revision":1,"file_priorities":{"0":7}}) + "\n")
                        process.stdin.flush()
                        priority_sent = True
                    if stop_early and 0 < bytes_done < len(PAYLOAD) and not process.stdin.closed:
                        process.stdin.close()
                elif event["event"] == "priority_applied":
                    revisions.append(event["revision"])
                    if test_priority and revisions == [0, 1]:
                        release_remainder.set()
                elif event["event"] in ("done", "stopped"):
                    if not process.stdin.closed:
                        process.stdin.close()
                    assert process.wait(timeout=8) == 0
                    if stop_early:
                        assert event["event"] == "stopped" and 0 < bytes_done <= CHECKPOINT, (event, bytes_done)
                        assert Path(request["resume_path"]).stat().st_size > 0
                    else:
                        assert event["event"] == "done" and bytes_done == len(PAYLOAD), event
                    assert saw_pieces, "transfer never reported a verified piece"
                    if test_priority:
                        assert priority_sent and revisions == [0,1], revisions
                    return
            raise TimeoutError(f"loopback transfer did not finish; bytes={bytes_done}")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=8)
            thread.join(timeout=8)



def check_adoption(exe, root, server):
    manifest = root / "adoption.torrent"
    manifest.write_bytes(fixture(True, False, server.server_port))
    dest = root / "adoption"
    dest.mkdir()
    prefix = 2 * PIECE
    # Two valid pieces and a damaged third piece, without a resume file.
    (dest / NAME).write_bytes(PAYLOAD[:prefix] + bytes(PIECE))
    server.requested_gets = Queue()
    try:
        run(exe, {"protocol": 1, "source": str(manifest), "source_kind": "file",
                  "destination": str(dest), "resume_path": str(root / "adoption.resume"),
                  "seed_seconds": 0})
        assert (dest / NAME).read_bytes() == PAYLOAD
        ranges = []
        while not server.requested_gets.empty():
            ranges.append(server.requested_gets.get_nowait())
        assert ranges and min(start for start, _ in ranges) == prefix, ranges
        print("PASS: existing valid pieces reused; only damaged or missing data was requested", flush=True)
    finally:
        del server.requested_gets


def main(exe, adoption_only=False):
    exe = Path(exe).resolve(strict=True)
    with TemporaryDirectory(prefix="cdm-loopback-") as lab, ThreadingHTTPServer(("127.0.0.1",0), Seed) as server:
        root = Path(lab)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            if adoption_only:
                check_adoption(exe, root, server)
                return
            for label,v1,v2 in (("v1",True,False),("v2",False,True),("hybrid",True,True)):
                path = root / f"{label}.torrent"
                path.write_bytes(fixture(v1,v2,server.server_port))
                dest = root / label
                dest.mkdir()
                req = {"protocol":1,"source":str(path),"source_kind":"file","destination":str(dest),
                       "resume_path":str(root / f"{label}.resume"),"download_limit":64000,"seed_seconds":0}
                if label in ("v2", "hybrid"):
                    release = threading.Event()
                    server.release_remainder = release
                    try:
                        if label == "v2":
                            # Close stdin on real partial progress, just as CDM
                            # does. Only restart after the sidecar has exited.
                            run(exe, req, stop_early=True)
                        else:
                            req.update(file_indices=[0], file_priorities={})
                            run(exe, req, test_priority=True, release_remainder=release)
                    finally:
                        release.set()
                        del server.release_remainder
                if label != "hybrid":
                    run(exe, req)
                assert (dest/NAME).read_bytes() == PAYLOAD
                print(f"PASS: isolated {label} transfer",flush=True)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main(sys.argv[1], adoption_only="--existing-files-only" in sys.argv[2:])
