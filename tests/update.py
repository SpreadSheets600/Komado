import json
import sqlite3
import sys
import time
from pathlib import Path

TABLES = {
    "works": 3,
    "progress": 60,
    "bookmarks": 1,
    "entries": 2,
    "categories": 1,
    "work_categories": 1,
    "downloads": 1,
    "links": 1,
    "tracks": 1,
    "extensions": 1,
    "settings": 3,
}
WHERE_KOMADO_IS = "local.links"
RETIRED = {"komado.archive"}


def fill(db, folder):
    now = int(time.time())
    kept = Path(folder) / "Chapter 1"
    kept.mkdir(parents=True)
    (kept / "001.txt").write_text("Once upon a time.", encoding="utf-8")
    entry = json.dumps({"url": "one", "name": "Chapter 1", "number": 1})
    link = {"pkg": "local", "source": "local", "source_name": "This device", "url": "one", "title": "One"}
    for kind in ("anime", "manga", "novel"):
        key = f"kept:{kind}"
        body = {"key": key, "kind": kind.upper(), "title": f"A {kind} from before", "facts": ["Kept"], "link": link}
        works = "INSERT INTO works (key, kind, body, saved_at) VALUES (?, ?, ?, ?)"
        db.execute(works, (key, kind, json.dumps(body), now))
        for number in range(1, 21):
            db.execute(
                "INSERT INTO progress (work, entry, label, position, total, done, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                (key, f"n{number}", f"Number {number}", 10, 20, number < 20, now - number * 3600),
            )
    novel = "kept:novel"
    db.execute("INSERT INTO bookmarks (work, entry, label, page, note, at) VALUES (?, 'n1', 'Chapter 1', 3, 'Here', ?)", (novel, now))
    for number in (1, 2):
        db.execute("INSERT INTO entries (work, key, body, found_at) VALUES (?, ?, ?, ?)", (novel, f"n{number}", entry, now))
    db.execute("INSERT INTO categories (id, name) VALUES (7, 'Rainy days')")
    db.execute("INSERT INTO work_categories (work, category) VALUES (?, 7)", (novel,))
    db.execute(
        "INSERT INTO downloads (work, key, entry, link, folder, state, done, total, bytes) VALUES (?, 'n1', ?, ?, ?, 'done', 1, 1, 17)",
        (novel, entry, json.dumps(link), str(kept)),
    )
    db.execute("INSERT INTO links (work, pkg, source, body) VALUES (?, 'local', 'local', ?)", (novel, json.dumps(link)))
    db.execute("INSERT INTO tracks (work, service, id, title) VALUES (?, 'kitsu', '12', 'One')", (novel,))
    looks = {"reader.layout": "double", "welcomed": "1", "novel.look": json.dumps({"paper": "sepia", "size": 21})}
    db.executemany("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)", looks.items())
    db.commit()


def rows(db):
    db.row_factory = sqlite3.Row
    found = {table: [dict(row) for row in db.execute(f"SELECT * FROM {table}")] for table in TABLES}
    found["settings"] = [row for row in found["settings"] if row["key"] != WHERE_KOMADO_IS]
    own = [row for row in found["extensions"] if row["pkg"].startswith("komado.")]
    for row in own:
        del row["body"]
    return found


def compare(before, after):
    lost = []
    for table, least in TABLES.items():
        if len(before[table]) < least:
            lost.append(f"{table} had only {len(before[table])} rows before the update")
        rows = before[table]
        if table == "extensions":
            rows = [row for row in rows if row["pkg"] not in RETIRED]
            lost.extend(f"extensions: {row['pkg']} stayed after the update" for row in after[table] if row["pkg"] in RETIRED)
        for row in rows:
            if not any(row.items() <= other.items() for other in after[table]):
                lost.append(f"{table}: {row}")
    for line in lost:
        print(f"::error::Not the same after the update: {line}")
    print(", ".join(f"{len(after[table])} {table}" for table in TABLES))
    sys.exit(bool(lost))


task, library, place = sys.argv[1:]
connection = sqlite3.connect(library)
if task == "fill":
    fill(connection, place)
elif task == "remember":
    Path(place).write_text(json.dumps(rows(connection)), encoding="utf-8")
else:
    compare(json.loads(Path(place).read_text(encoding="utf-8")), rows(connection))
