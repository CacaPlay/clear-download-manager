"""Fail closed: actual DOM + IPC + dispatcher output or no passing receipt."""
import argparse
import json
from pathlib import Path

def verify(report:dict,server:dict)->None:
    assert report["status"]=="PASS",report.get("reason")
    assert report["candidateOnly"] is True and report["debugAssertions"] is False
    assert report["actualDesktopDom"] is True and report["fixtureControlledTiming"] is True
    cases=report["cases"]
    assert set(cases)=={"stale","early","late","wrong"}
    def events(case):
        return {event:ms for event,ms in case["events"]}
    stale=cases["stale"]; early=cases["early"]; late=cases["late"]; wrong=cases["wrong"]
    assert "stashed-stale" in events(stale) and stale["jobId"] is None
    assert "stale-rejected" in events(early)
    assert "native-registry-rejected" in events(stale)
    assert "native-registry-redeemed" not in events(stale)
    assert "native-rows-inserted" not in events(stale)
    for case in [early,late,wrong]:
        observed = events(case)
        assert "selected-provisional" in observed and "clicked-download" in observed
        for stage in ("dom-click-propagated", "native-entered", "native-destination-ready",
                      "native-current-operation", "native-runtime-verified", "native-registry-redeemed",
                      "native-proof-encoded", "native-rows-inserted"):
            assert stage in observed, f"missing actual submit boundary: {stage}"
        assert case["firstMs"]<=events(case)["selected-provisional"]<=events(case)["clicked-download"]<=case["queueMs"]<=case["terminalMs"]
        assert isinstance(case["jobId"],int)
    assert len({c["jobId"] for c in [early,late,wrong]})==3
    assert early["queueDuringHold"] is True and early["completedExact"] is True
    assert late["queueDuringHold"] is False and late["completedExact"] is True
    assert late["finalMaxHeight"]==1080 and "late-preserved" in events(late)
    assert late["finalMs"]<=events(late)["late-preserved"]
    assert wrong["queueDuringHold"] is True and wrong["rejectedExact"] is True and not wrong["completedExact"]
    assert server["GET /stale-stream.mpd"]==1 and server["GET /early-stream.mpd"]>=2 and server["GET /late-stream.mpd"]>=3 and server["GET /wrong-stream.mpd"]>=2
    assert server.get("GET /hd.mp4",0)==0, "selected 720 must not silently download 1080"
    print("EXACT_DESKTOP_REAL_IPC_DISPATCHER_OUTPUT_VERIFIED release-optimized; stale + late + missing-format rejection")

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--report",type=Path,required=True)
    p.add_argument("--server-report",type=Path,required=True)
    args=p.parse_args()
    verify(json.loads(args.report.read_text(encoding="utf-8-sig")),json.loads(args.server_report.read_text(encoding="utf-8-sig")))
if __name__=="__main__":
    main()
