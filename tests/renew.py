import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def server(archive: Path) -> ThreadingHTTPServer:
    body = archive.read_bytes()

    class Releases(BaseHTTPRequestHandler):
        def do_GET(self):
            home = f"http://127.0.0.1:{self.server.server_port}"
            asset = {
                "name": archive.name,
                "size": len(body),
                "digest": f"sha256:{hashlib.sha256(body).hexdigest()}",
                "browser_download_url": f"{home}/files/{archive.name}",
            }
            latest = json.dumps({"tag_name": "v99.0.0", "assets": [asset]}).encode()
            answer = latest if self.path == "/latest" else body
            self.server.asked.append(self.path)
            self.send_response(200)
            self.send_header("Content-Length", str(len(answer)))
            self.end_headers()
            self.wfile.write(answer)

        def log_message(self, *_):
            pass

    releases = ThreadingHTTPServer(("127.0.0.1", 0), Releases)
    releases.asked = []
    return releases


def wait(what: str, seconds: int, done):
    for _ in range(seconds * 2):
        if done():
            return
        time.sleep(0.5)
    sys.exit(f"::error::After {seconds} seconds: {what}")


def renew(archive: Path):
    home = Path(tempfile.mkdtemp()).resolve()
    if sys.platform == "darwin":
        subprocess.run(["ditto", "-x", "-k", archive, home], check=True)
        root = home / "Komado.app"
        program, mark, kept = root / "Contents/MacOS/komado", root / "Contents/before", None
    else:
        shutil.unpack_archive(archive, home)
        root = home / "komado"
        program = root / ("komado.exe" if os.name == "nt" else "komado")
        mark, kept = root / "runtime/before", root / "mine"
        kept.write_text("mine", encoding="utf-8")
    mark.touch()
    releases = server(archive)
    threading.Thread(target=releases.serve_forever, daemon=True).start()
    env = os.environ | {
        "KOMADO_RELEASES": f"http://127.0.0.1:{releases.server_port}/latest",
        "KOMADO_OPEN": "home" if sys.platform == "linux" else "settings:update",
        "KOMADO_SIZE": "1000x700",
        "XDG_DATA_HOME": str(home / "data"),
        "XDG_CACHE_HOME": str(home / "cache"),
        "XDG_CONFIG_HOME": str(home / "config"),
    }
    env.pop("KOMADO_RUNTIME", None)
    windows = os.name == "nt"
    find = ["tasklist", "/FI", "IMAGENAME eq komado.exe", "/NH"] if windows else ["pgrep", "-f", "komado --renewed"]
    with open("renew.log", "w", encoding="utf-8") as log:
        before = subprocess.Popen([program], env=env, stdout=log, stderr=log)
        try:
            if sys.platform == "linux":
                wait("nobody asked for a new version", 60, lambda: "/latest" in releases.asked)
                time.sleep(3)
                subprocess.run(["xdotool", "mousemove", "587", "562", "click", "1"], check=True)
                wait("Update was pressed and nothing was fetched", 20, lambda: len(releases.asked) > 1)
            wait("the old version is still there", 180, lambda: before.poll() is not None and not mark.exists())
            wait("the new version did not open", 60, lambda: not (root / ".renew").exists())
            time.sleep(12)
            assert before.returncode == 0, before.returncode
            running = subprocess.run(find, check=False, capture_output=True, text=True).stdout
            assert ("komado.exe" in running) if windows else running, "the new version closed again"
            assert kept is None or kept.read_text(encoding="utf-8") == "mine"
        finally:
            before.kill()
            stop = ["taskkill", "/F", "/IM", "komado.exe"] if windows else ["pkill", "-f", "komado --renewed"]
            subprocess.run(stop, check=False)
            print(Path("renew.log").read_text(encoding="utf-8", errors="replace"))
    print("Komado took the new version in, and opened again.")


renew(Path(sys.argv[1]).resolve())
