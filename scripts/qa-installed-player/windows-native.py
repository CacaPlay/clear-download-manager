import ctypes as c
from ctypes import wintypes as t
import json
from pathlib import Path
import sqlite3
import sys

if sys.argv[1] == "seed":
    db, mp4, url = sys.argv[2:]
    path = Path(mp4).resolve(strict=True)
    assert Path(db).is_file()
    with sqlite3.connect(db, timeout=8) as conn:
        conn.execute("PRAGMA foreign_keys=ON")
        job = conn.execute(
            "INSERT INTO jobs(title,progress,status) VALUES(?,100,'completed')",
            ("Installed CDM fixture",),
        ).lastrowid
        conn.execute(
            "INSERT INTO media_jobs(job_id,source_url,format_selector,output_mode,destination_dir,output_path) VALUES(?,?,?,?,?,?)",
            (job, url, "best", "video_mp4", str(path.parent), str(path)),
        )
    print(job)
    sys.exit(0)

user = c.WinDLL("user32", use_last_error=True)
user.SetProcessDPIAware()
user.GetForegroundWindow.restype = t.HWND
user.GetWindowThreadProcessId.argtypes = [t.HWND, c.POINTER(t.DWORD)]
user.GetClientRect.argtypes = [t.HWND, c.POINTER(t.RECT)]
user.ClientToScreen.argtypes = [t.HWND, c.POINTER(t.POINT)]
user.IsZoomed.argtypes = [t.HWND]
window = user.GetForegroundWindow()
owner = t.DWORD()
user.GetWindowThreadProcessId(window, c.byref(owner))
if owner.value != int(sys.argv[2]):
    raise SystemExit("The focused window is not the isolated CDM Test process")
action = sys.argv[1]
if action == "state":
    print(json.dumps({"maximized": bool(user.IsZoomed(window)), "window": window}))
elif action == "escape":
    user.keybd_event(0x1B, 0, 0, 0)
    user.keybd_event(0x1B, 0, 2, 0)
else:
    assert action in ("move", "click")
    x, y, width, height = map(float, sys.argv[3:])
    assert 0 <= x < width and 0 <= y < height
    client = t.RECT()
    point = t.POINT()
    assert user.GetClientRect(window, c.byref(client))
    assert user.ClientToScreen(window, c.byref(point))
    assert user.SetCursorPos(point.x + int(x * client.right / width),
                             point.y + int(y * client.bottom / height))
    if action == "click":
        user.mouse_event(2, 0, 0, 0, 0)
        user.mouse_event(4, 0, 0, 0, 0)
