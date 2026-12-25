import json
import random
import sqlite3
import sys
import time
import urllib.request

ANIME = [21, 16498, 101922, 5114, 127230, 20605, 154587, 1535, 20583]
MANGA = [105778, 105398, 30013, 101517, 30002, 85486]
KEPT = [105778, 16498, 101922, 105398, 154587, 5114, 21, 20605, 101517, 30013, 1535, 85486, 127230, 30002, 20583]
FIELDS = """id type format title { english romaji } coverImage { extraLarge color } bannerImage genres episodes
chapters seasonYear startDate { year } averageScore status description(asHtml: false)"""


def titles():
    query = f"query ($ids: [Int]) {{ Page(perPage: 50) {{ media(id_in: $ids) {{ {FIELDS} }} }} }}"
    body = json.dumps({"query": query, "variables": {"ids": ANIME + MANGA}}).encode()
    headers = {"Content-Type": "application/json", "Accept": "application/json", "User-Agent": "Komado"}
    answer = urllib.request.urlopen(urllib.request.Request("https://graphql.anilist.co", body, headers), timeout=60)
    return {media["id"]: media for media in json.load(answer)["data"]["Page"]["media"]}


def work(media):
    year = media["seasonYear"] or media["startDate"]["year"]
    form = {"TV": "TV", "MANGA": "Manga"}.get(media["format"], "Anime")
    return {
        "key": f"al:{media['id']}",
        "kind": media["type"],
        "title": media["title"]["english"] or media["title"]["romaji"],
        "cover": media["coverImage"]["extraLarge"],
        "banner": media["bannerImage"],
        "color": media["coverImage"]["color"],
        "facts": [form, str(year), f"{media['averageScore']}%"],
        "genres": media["genres"],
        "anilist": media["id"],
    }


def local(title, kind, folder):
    link = {"pkg": "local", "source": "local", "source_name": "This device", "url": f"{folder}/{title}", "title": title}
    cover = f"file://{folder}/{title}/cover.jpg".replace(" ", "%20")
    return {
        "key": f"local:{title}", "kind": kind, "title": title, "cover": cover, "banner": cover,
        "facts": ["On this device"], "link": link,
    }


def alice(db):
    body = json.loads(db.execute("SELECT body FROM extensions WHERE pkg = 'komado.gutenberg'").fetchone()[0])
    source = body["sources"][0]
    title = "Alice's Adventures in Wonderland"
    link = {"pkg": "komado.gutenberg", "source": source["id"], "source_name": source["name"], "url": "11", "title": title}
    cover = "https://www.gutenberg.org/cache/epub/11/pg11.cover.medium.jpg"
    return {"key": "alice", "kind": "NOVEL", "title": title, "cover": cover, "facts": ["Novel", "1865"], "link": link}


def main():
    random.seed(11)
    db = sqlite3.connect(sys.argv[1])
    folder = sys.argv[2]
    now = int(time.time())
    known = titles()
    works = [local("Pepper & Carrot", "MANGA", folder), local("Sintel", "ANIME", folder), alice(db)]
    works += [work(known[id]) for id in KEPT if id in known]
    for place, body in enumerate(works):
        row = (body["key"], body["kind"].lower(), json.dumps(body), now - place * 60)
        db.execute("INSERT OR REPLACE INTO works (key, kind, body, saved_at) VALUES (?, ?, ?, ?)", row)
    add = "INSERT OR REPLACE INTO progress (work, entry, label, position, total, done, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)"
    db.execute(add, ("local:Sintel", "n1", "Episode 1", 22.6, 52, 0, now - 1))
    db.execute(add, ("local:Pepper & Carrot", "n14", "Chapter 14", 3, 10, 0, now - 2))
    db.execute(add, ("alice", "n1", "Chapter 1", 0, 60, 0, now - 3))
    begun = [work(known[id]) for id in KEPT if id in known]
    for back in range(1, 356):
        busy = random.choice([0, 0, 1, 1, 2, 3, 5, 8])
        for ix in range(busy):
            body = begun[min(int(random.expovariate(0.28)), len(begun) - 1)]
            long, unit = (1440, "Episode") if body["kind"] == "ANIME" else (20, "Chapter")
            db.execute(add, (body["key"], f"n{back * 10 + ix}", f"{unit} {back}", long, long, 1, now - back * 86400))
    looks = {
        "welcomed": "1",
        "local.folder": folder,
        "look.opening": "0",
        "reader.layout": "double",
        "novel.look": json.dumps({"paper": "sepia", "size": 21, "sans": False, "leading": 165, "width": 680}),
        "player.subtitles": json.dumps({"font": "Jersey 20", "color": "#ffe14d", "size": 1.4, "edge": "thick"}),
    }
    db.executemany("INSERT OR REPLACE INTO settings VALUES (?, ?)", looks.items())
    db.commit()


main()
