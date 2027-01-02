"""Fixed loopback-only, authored synthetic DASH fixture for dedicated Windows QA.
No public network, provider simulation credentials, music or remote media.
"""
import argparse
from collections import Counter
import http.server
import json
from pathlib import Path
import threading
import xml.etree.ElementTree as ET

PORT=49302
MEDIA={"/v.mp4":("v.mp4","video/mp4"),"/a.m4a":("a.m4a","audio/mp4"),"/hd.mp4":("hd.mp4","video/mp4")}
SCENARIOS={"/stale.html","/early.html","/late.html","/wrong.html"}
MANIFESTS={path.replace(".html","-stream.mpd"):path for path in SCENARIOS}
NS="urn:mpeg:dash:schema:mpd:2011"

def manifest(base:bytes,path:str,fetch:int)->bytes:
    if path not in MANIFESTS:
        raise ValueError("unknown scenario")
    root=ET.fromstring(base)
    video=root.find(f".//{{{NS}}}AdaptationSet[@contentType='video']")
    first=video.find(f"{{{NS}}}Representation")
    if path=="/wrong-stream.mpd" and fetch>=2:
        first.set("id","137")
    if path=="/late-stream.mpd" and fetch>=2:
        hd=ET.SubElement(video,f"{{{NS}}}Representation",{
            "id":"137","bandwidth":"90000","codecs":"avc1.640028",
            "width":"1920","height":"1080","frameRate":"30",
        })
        ET.SubElement(hd,f"{{{NS}}}BaseURL").text="hd.mp4"
    ET.register_namespace("",NS)
    return ET.tostring(root,encoding="utf-8",xml_declaration=True)

class FixtureServer(http.server.ThreadingHTTPServer):
    allow_reuse_address=False
    def __init__(self,fixture:Path,report:Path):
        self.files={path:(kind,(fixture/name).read_bytes()) for path,(name,kind) in MEDIA.items()}
        self.base=(fixture/"fixture.mpd").read_bytes()
        self.report=report
        self.counts=Counter()
        self.lock=threading.Lock()
        super().__init__(("127.0.0.1",PORT),Handler)
    def record(self,path,method):
        with self.lock:
            key=f"{method} {path}"
            self.counts[key]+=1
            state=dict(self.counts)
            temp=self.report.with_suffix(".tmp")
            temp.write_text(json.dumps(state,sort_keys=True),encoding="utf-8")
            temp.replace(self.report)
            return self.counts[f"GET {path}"]

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_HEAD(self): self.respond("HEAD")
    def do_GET(self): self.respond("GET")
    def respond(self,method):
        if self.path in SCENARIOS:
            self.server.record(self.path,method)
            scenario=self.path.removeprefix("/").removesuffix(".html")
            # Duration is the actual one-second authored media, not injected
            # into CDM's extractor result. yt-dlp parses this page normally.
            metadata={"@context":"https://schema.org","@type":"VideoObject",
                      "name":f"QA {scenario}","description":"Authored synthetic media",
                      "duration":"PT1S","uploadDate":"2027-01-01",
                      "contentUrl":f"http://127.0.0.1:{PORT}/{scenario}-stream.mpd"}
            content=("<html><title>QA fixture</title><script type='application/ld+json'>"
                     +json.dumps(metadata)+"</script></html>").encode()
            kind="text/html"
        elif self.path in MANIFESTS:
            fetch=max(1,self.server.record(self.path,method))
            content=manifest(self.server.base,self.path,fetch)
            kind="application/dash+xml"
        elif self.path in self.server.files:
            self.server.record(self.path,method)
            kind,content=self.server.files[self.path]
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type",kind)
        self.send_header("Content-Length",str(len(content)))
        self.send_header("Cache-Control","no-store")
        self.end_headers()
        if method=="GET":
            self.wfile.write(content)

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--fixture",type=Path,required=True)
    parser.add_argument("--report",type=Path,required=True)
    args=parser.parse_args()
    with FixtureServer(args.fixture,args.report) as server:
        args.report.write_text("{}",encoding="utf-8")
        server.serve_forever()

if __name__=="__main__":
    main()
