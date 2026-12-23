#!/usr/bin/env python3
"""As much of AniList as keeping a list alike needs, with one account and nothing kept.

    python3 tests/site/anilist.py [port]        prints the port it is on
    KOMADO_ANILIST=http://127.0.0.1:<port>/ komado

Any token is Mika's. `POST /edit` does what Mika would do on the site: {"id": 1, "status": "PAUSED",
"progress": 5}, or {"id": 1, "status": null} to take it off. `GET /list` is the list as it is now."""

import json
import re
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TITLES = {
    1: ("ANIME", "Paper Lanterns", 12),
    2: ("ANIME", "The Last Tram", 24),
    3: ("MANGA", "Rain Over Mizu", 40),
    4: ("MANGA", "A Cat of No Importance", 80),
    5: ("MANGA", "Lighthouse Letters", 18),
    6: ("ANIME", "Copper Garden", 13),
}
entries = {}
clock = int(time.time()) - 1000


def edit(media, **changes):
    """AniList's own rules: every change has a time, and what is completed has been seen to the end."""
    global clock
    clock += 1
    entry = entries.setdefault(media, {"id": 900 + media, "status": "CURRENT", "progress": 0, "score": 0})
    entry.update({key: value for key, value in changes.items() if value is not None}, updatedAt=clock)
    if changes.get("status") == "COMPLETED":
        entry["progress"] = TITLES[media][2]
    return entry


def media(number):
    kind, title, count = TITLES[number]
    return {
        "id": number,
        "type": kind,
        "title": {"romaji": title, "english": title},
        "episodes": count if kind == "ANIME" else None,
        "chapters": count if kind == "MANGA" else None,
        "mediaListEntry": entries.get(number),
    }


def row(number):
    return {**entries[number], "media": media(number)}


def answer(query, variables):
    if "Viewer" in query:
        return {"Viewer": {"id": 7, "name": "Mika"}}
    if "MediaListCollection" in query:
        kind = re.search(r"type: (\w+)", query)[1]
        rows = [row(number) for number in entries if TITLES[number][0] == kind]
        return {"MediaListCollection": {"hasNextChunk": False, "lists": [{"entries": rows}]}}
    if "mediaList(" in query:
        rows = sorted(map(row, entries), key=lambda row: -row["updatedAt"])
        return {"Page": {"mediaList": rows[:50]}}
    if "DeleteMediaListEntry" in query:
        for number in [number for number, entry in entries.items() if entry["id"] == variables["id"]]:
            del entries[number]
        return {"DeleteMediaListEntry": {"deleted": True}}
    if "SaveMediaListEntry" in query and "$id" in query:
        score = variables["score"] / 10
        return {"SaveMediaListEntry": edit(variables["id"], status=variables.get("status"), score=score, progress=variables["progress"])}
    if "SaveMediaListEntry" in query:
        saved = {}
        for name, text in re.findall(r"(m\d+): SaveMediaListEntry\(([^)]*)\)", query):
            asked = dict(re.findall(r"(\w+): (\w+)", text))
            number = int(asked["mediaId"])
            saved[name] = edit(number, status=asked.get("status"), progress=int(asked["progress"])) if number in TITLES else None
        return saved
    if "Media(id" in query:
        return {"Media": media(variables["id"])}
    if "Page" in query:
        return {"Page": {"media": [media(number) for number in TITLES]}}
    return None


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        self.reply({str(number): entry for number, entry in entries.items()})

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/edit":
            number = asked.pop("id")
            if asked.get("status", "") is None:
                entries.pop(number, None)
            else:
                edit(number, **asked)
            return self.reply({})
        data = answer(asked["query"], asked.get("variables") or {})
        self.reply({"data": data} if data else {"errors": [{"message": "This is only a part of AniList."}]})

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        # Nobody else is here to share it with.
        self.send_header("X-RateLimit-Limit", "9000")
        self.send_header("X-RateLimit-Remaining", "8999")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    for number, status, progress in [(1, "CURRENT", 3), (2, "PLANNING", 0), (3, "PAUSED", 11), (6, "COMPLETED", 13)]:
        edit(number, status=status, progress=progress)
    server = ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 0), Site)
    print(server.server_port, flush=True)
    server.serve_forever()
