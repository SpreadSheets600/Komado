"""The website behind host/testext, for the tests and screenshots CI takes.

    python3 tests/site/serve.py <port> <folder with video files>

It answers what the test extensions ask for. Pictures are only given to requests with the header
the extensions add, which shows they went through the extension's own client.
"""

import json
import re
import struct
import sys
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT, VIDEOS = int(sys.argv[1]), Path(sys.argv[2])
PAGES = 8

SERIES = {
    "url": "/series/1",
    "title": "Fixture One",
    "cover": "/img/cover-1.png",
    "author": "A. Writer",
    "description": "A test series.",
    "genres": ["Action", "Drama"],
}
ANIME = {
    "url": "/anime/1",
    "title": "Fixture Anime",
    "cover": "/img/cover-2.png",
    "studio": "A. Studio",
    "description": "A test anime.",
}

NOVEL = {
    "url": "/novel/1",
    "title": "Fixture Novel",
    "cover": "/img/cover-3.png",
    "description": "A test novel.",
}
STORY = (
    "The lamps along the harbour went out one by one, and nobody on the quay looked up to see it.",
    "“You counted them?” she asked. He had not. <i>Nobody counts lamps</i>, he thought, until they are <b>gone</b>.",
    "By morning the water had taken the lowest step. It left behind a line of salt, a single glove, and a letter with "
    "the ink still wet.",
)


def numbered(kind: str, name: str) -> list[dict]:
    return [
        {"url": f"/{kind}/{n}", "name": f"{name} {n}", "number": n, "date": f"2026-01-{n:02}"}
        for n in range(12, 0, -1)
    ]


def web_page(path: str):
    """The site as people see it, for host scripts that read HTML (tests/site/mangayomi.js)."""
    kind, _, rest = path.removeprefix("/web/").partition("/")
    if match := re.fullmatch(r"chapter/(\d+)", rest):
        body = "".join(f"<p>{text}</p>" for text in STORY * 12)
        return f"<h2>Chapter {match[1]}</h2>{body}<p>* * *</p><blockquote>Come before the tide.</blockquote>"
    item = {"anime": ANIME, "novel": NOVEL}.get(kind, SERIES)
    entries = "Episode" if kind == "anime" else "Chapter"
    if rest == "search":
        return f"""<ul class="found"><li><a href="{item["url"]}"><img data-src="{item["cover"]}" src="/blank.png">
            <b>{item["title"]}</b></a></li></ul>"""
    return f"<h1>{item['title']}</h1><p class=about>{item['description']}</p><ol>" + "".join(
        f'<li><a href="{row["url"]}">{row["name"]}</a></li>' for row in numbered(entries.lower(), entries)
    )


def answer(path: str):
    if path.startswith("/web/"):
        return web_page(path)
    if path in ("/popular", "/search"):
        return {"items": [SERIES], "next": "false"}
    if path in ("/anime/popular", "/anime/search"):
        return {"items": [ANIME], "next": "false"}
    if path == "/series/1":
        return SERIES
    if path == "/anime/1":
        return ANIME
    if path == "/series/1/chapters":
        return {"chapters": numbered("chapter", "Chapter")}
    if path == "/anime/1/episodes":
        return {"episodes": numbered("episode", "Episode")}
    if re.fullmatch(r"/chapter/\d+/pages", path):
        return {"pages": [{"page": f"/page/{n}"} for n in range(1, PAGES + 1)]}
    if match := re.fullmatch(r"/page/(\d+)", path):
        return {"image": f"/img/page-{match[1]}.png"}
    if re.fullmatch(r"/episode/\d+/hosters", path):
        return {"hosters": [{"name": "Alpha", "url": "/hoster/alpha"}]}
    if path == "/hoster/alpha":
        return {
            "videos": [
                {"url": "/video/missing.m3u8", "title": "Broken 1080p", "resolution": 1080, "preferred": True},
                {"url": "/video/index.m3u8", "title": "Alpha 720p", "resolution": 720},
            ]
        }
    return None


def png(width: int, height: int, colour) -> bytes:
    rows = b"".join(b"\0" + b"".join(bytes(colour(x, y)) for x in range(width)) for y in range(height))

    def chunk(name: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def picture(name: str) -> bytes:
    number = int(re.search(r"\d+", name)[0])
    if name.startswith("cover"):
        tint = ((40, 120, 200), (200, 70, 110), (60, 150, 90))[number - 1]
        return png(300, 430, lambda x, y: [min(255, c * (200 + (x + y) % 90) // 220) for c in tint])

    # A page of panels: white gutters, a black outline, a grey inside that differs by page.
    def panel(x: int, y: int):
        across, down = (x - 20) % 285, (y - 20) % 320
        if x < 20 or y < 20 or across > 265 or down > 300:
            return (255, 255, 255)
        if across < 3 or down < 3 or across > 262 or down > 297:
            return (0, 0, 0)
        return ((90 + number * 14 + (across * down) // 900) % 256,) * 3

    return png(600, 980, panel)


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        if path.startswith("/video/"):
            file = VIDEOS / Path(path).name
            kind = "application/vnd.apple.mpegurl" if file.suffix == ".m3u8" else "video/mp2t"
            return self.reply(file.read_bytes(), kind) if file.is_file() else self.send_error(404)
        if self.headers.get("X-Test-Source") != "1":
            return self.send_error(403)
        if path.startswith("/img/"):
            return self.reply(picture(Path(path).name), "image/png")
        found = answer(path)
        if isinstance(found, str):
            return self.reply(found.encode(), "text/html; charset=utf-8")
        return self.reply(json.dumps(found).encode(), "application/json") if found else self.send_error(404)

    def do_POST(self):
        form = self.rfile.read(int(self.headers["Content-Length"])).decode()
        return self.do_GET() if form == "q=Fixture%20%26%20co" else self.send_error(400)

    def reply(self, body: bytes, kind: str):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", PORT), Site).serve_forever()
