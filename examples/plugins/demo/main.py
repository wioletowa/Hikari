#!/usr/bin/env python3
# Пример плагина: читает события из stdin (строка JSON — одно событие), пишет в stdout,
# что показать. Протокол — examples/plugins/AGENTS.md.
import json, os, sys, threading, time, zipfile

DATA = os.environ.get("HIKARI_DATA", "/tmp")
state = {"big": False, "n": 0, "params": {}, "track": "", "ws": "", "last": ""}
lock = threading.Lock()

def send(obj):
    with lock:
        sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
        sys.stdout.flush()

def draw():
    p = state["params"]
    text = str(state["n"])
    if p.get("seconds"):
        text += " · " + time.strftime("%S")
    send({"bar": "count", "text": text, "icon": "plus", "color": "accent"})
    send({"widget": "card", "title": p.get("greeting", "привет"),
          "text": str(state["n"]),
          "lines": [l for l in [state["track"], state["ws"], state["last"]] if l],
          "value": (state["n"] % 10) / 10})

    send({"tile": "step", "text": str(state["n"]), "on": state["n"] > 0})
    # окошко у бара: те же кирпичики годятся и виджету
    send({"popup": "count", "title": "счётчик", "text": "пример плагина", "ui": [
        {"type": "text", "text": str(state["n"]), "size": "big"},
        {"type": "progress", "value": (state["n"] % 10) / 10, "text": "до десятка"},
        {"type": "slider", "id": "set", "text": "сразу до", "value": min(state["n"], 100) / 100, "label": str(state["n"])},
        {"type": "toggle", "id": "big", "text": "шагать по десять", "on": state["big"]},
        {"type": "input", "id": "note", "hint": "заметка, Enter — сохранить", "value": state["last"]},
        {"type": "buttons", "items": [{"id": "zero", "text": "сбросить"}, {"id": "more", "text": "ещё", "icon": "plus", "primary": True}]},
    ]})

def pack(ev):
    # файл из кармана: читать его можно, а сделанное кладём в свою папку данных
    try:
        out = os.path.join(DATA, f"{ev['file']}.zip")
        size, done = max(os.path.getsize(ev["path"]), 1), 0
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z, open(ev["path"], "rb") as src, z.open(ev["name"], "w", force_zip64=True) as to:
            while chunk := src.read(1 << 20):
                to.write(chunk)
                done += len(chunk)
                send({"file": ev["file"], "progress": done / size})
        send({"file": ev["file"], "done": out})
    except Exception as e:
        send({"file": ev["file"], "error": str(e)})

def act(ev):
    i, v = ev["id"], ev.get("value")
    if i == "more":
        state["n"] += 10 if state["big"] else 1
    elif i == "zero":
        state["n"] = 0
    elif i == "set":
        state["n"] = round(v * 100)
    elif i == "big":
        state["big"] = v
    elif i == "note":
        state["last"] = v

def ticker():
    while True:
        time.sleep(1)
        if state["params"].get("seconds"):
            draw()

def main():
    threading.Thread(target=ticker, daemon=True).start()
    for line in sys.stdin:  # EOF — шелл ушёл или выключил плагин
        ev = json.loads(line)
        e = ev.get("event")
        if e in ("start", "params"):
            state["params"] = ev.get("params", {})
        elif e == "click":
            state["n"] = 0 if ev.get("button") == "right" else state["n"] + 1
        elif e == "action":
            act(ev)
        elif e == "tile":
            state["n"] += 1
        elif e == "file":
            threading.Thread(target=pack, args=(ev,), daemon=True).start()
            continue
        elif e == "scroll":
            step = int(state["params"].get("step", "1"))
            state["n"] += step if ev.get("dir") == "up" else -step
        elif e == "track":
            state["track"] = f"♪ {ev['title']} — {ev['artist']}" if ev.get("title") else ""
        elif e == "workspace":
            state["ws"] = f"стол {ev.get('idx')}"
        elif e == "notify":
            state["last"] = f"✉ {ev.get('summary', '')}"
        elif e == "query":
            q = ev["text"]
            send({"results": q, "items": [
                {"title": f"скопировать «{q}»", "sub": "в буфер обмена", "copy": q},
                {"title": f"счётчик = {len(q)}", "sub": "длина запроса", "id": f"set:{len(q)}"},
            ]})
            continue
        elif e == "pick" and ev["id"].startswith("set:"):
            state["n"] = int(ev["id"][4:])
            send({"notify": {"title": "пример", "body": f"счётчик = {state['n']}"}})
        draw()

main()
