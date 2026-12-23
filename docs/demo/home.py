"""Makes the folder of data (KODA_HOME) of someone who has listened to the demo library all year.

    python docs/demo/home.py <library folder> <home folder> [the library's path on the phone]
"""
import json, random, sys, time
from pathlib import Path

from library import ALBUMS, LISTS

music, home = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
at = sys.argv[3].rstrip("/") if len(sys.argv) > 3 else None  # where the phone has the music
config = home / "config" / "zuno-vlc"
config.mkdir(parents=True, exist_ok=True)
rnd = random.Random(7)
songs = []
for i, (artist, album, _, genre, *_, titles) in enumerate(ALBUMS):
    for k, title in enumerate(titles):
        file = music / artist / album / f"{k + 1:02} {title}.mp3"
        item = {"kind": "local", "path": f"{at}/{file.relative_to(music).as_posix()}" if at else str(file), "title": title, "artist": artist, "album": album,
                "duration": 150 + (i * 37 + k * 53) % 95, "art_key": f"{artist}\x1f{album}".lower()}
        songs.append((i, genre, rnd.random() ** 2, item))

now = int(time.time())
plays = []
for day in range(330):
    for _ in range(rnd.randint(2, 11)):
        i, genre, _, item = rnd.choices(songs, [s[2] + 0.05 for s in songs])[0]
        plays.append({"t": now - day * 86400 - rnd.randint(0, 50000), "k": "f:" + item["path"].lower(), "title": item["title"], "artist": item["artist"],
                      "genre": genre, "secs": item["duration"] * rnd.uniform(0.6, 1), "counted": True, "item": item})
plays.sort(key=lambda p: p["t"])
(config / "history.jsonl").write_text("\n".join(json.dumps(p, ensure_ascii=False) for p in plays) + "\n", encoding="utf-8")

lists = [{"id": 0, "name": "Mis favoritos", "items": [s[3] for s in sorted(songs, key=lambda s: -s[2])[:14]]}]
for n, (name, albums) in enumerate(LISTS.items(), 1):
    items = [s[3] for s in songs if s[0] in albums]
    rnd.shuffle(items)
    lists.append({"id": n, "name": name, "items": items})
(config / "playlists.json").write_text(json.dumps(lists, ensure_ascii=False), encoding="utf-8")

settings = json.loads((config / "settings.json").read_text(encoding="utf-8")) if (config / "settings.json").exists() else {}
settings.update(library_roots=[at or str(music)], last_dir=at or str(music), sort_key=1, jam_name="Lucía", volume=60.0, visualizer=10, update_auto=False, connect_enabled=False)
(config / "settings.json").write_text(json.dumps(settings, ensure_ascii=False), encoding="utf-8")
print(len(plays), "plays,", len(lists), "lists")
