"""Offline sidecar contract smoke. Pass the built sidecar path."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

def benc(value):
    if isinstance(value,int):
        return f"i{value}e".encode()
    if isinstance(value,bytes):
        return str(len(value)).encode()+b":"+value
    if isinstance(value,dict):
        return b"d"+b"".join(benc(k)+benc(value[k]) for k in sorted(value))+b"e"
    raise TypeError(type(value))

def command(exe, verb, request):
    return subprocess.run([exe,verb],input=(json.dumps(request)+"\n").encode(),capture_output=True,timeout=15)

def main(exe):
    version=subprocess.check_output([exe,"--version"],timeout=10)
    assert b"2.1.3" in version
    with tempfile.TemporaryDirectory() as temp:
        root=Path(temp)
        files=b"one synthetic file, no trackers or peers"
        fixture=root/"data.torrent"
        fixture.write_bytes(benc({b"info":{b"length":len(files),b"name":b"test.txt",b"piece length":16384,b"pieces":hashlib.sha1(files).digest()}}))
        req={"protocol":1,"source":str(fixture),"source_kind":"file"}
        result=command(exe,"inspect",req)
        assert result.returncode==0,result.stderr
        answer=json.loads(result.stdout)
        assert answer["event"]=="metadata" and answer["format"]=="v1"
        assert answer["files"]==[{"index":0,"path":"test.txt","bytes":len(files)}]
        result=command(exe,"inspect",{**req,"protocol":29})
        assert result.returncode!=0 and json.loads(result.stdout)["event"]=="error"
        result=command(exe,"inspect",{**req,"source_kind":"magnet"})
        assert result.returncode!=0 and json.loads(result.stdout)["event"]=="error"
        # A short third block proves the final leaf is hashed unpadded and that
        # the fourth zero hash is inserted at the leaf level, not in the file.
        payload=hashlib.shake_256(b"CDM fixture v2").digest(2*16384+13)
        (root/"data.bin").write_bytes(payload)
        leaves=[hashlib.sha256(payload[i:i+16384]).digest() for i in range(0,len(payload),16384)]
        h=lambda x: hashlib.sha256(x).digest()
        merkle=h(h(leaves[0]+leaves[1])+h(leaves[2]+bytes(32)))
        torrent=root/"pure-v2.torrent"
        info={b"file tree":{b"data.bin":{b"":{b"length":len(payload),b"pieces root":merkle}}},
              b"name":b"data.bin",b"meta version":2,b"piece length":65536}
        torrent.write_bytes(benc({b"info":info,b"piece layers":{}}))
        req_v2={**req,"source":str(torrent),"destination":str(root)}
        result=command(exe,"verify-v2",req_v2)
        assert result.returncode==0 and json.loads(result.stdout)=={"event":"verified","matches":True},result
        wrong=payload[:16384]+bytes([payload[16384]^255])+payload[16385:]
        (root/"data.bin").write_bytes(wrong)
        result=command(exe,"verify-v2",req_v2)
        assert result.returncode==0 and json.loads(result.stdout)=={"event":"verified","matches":False},result
        assert (root/"data.bin").read_bytes()==wrong

    print("PASS: version, offline manifest, malformed protocol, BEP 52 integrity and read-only mismatch")

if __name__=="__main__":
    main(sys.argv[1])
