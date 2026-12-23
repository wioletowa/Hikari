#!/usr/bin/env python3
# Пример инструментов скриншотилки. Рисуют двумя способами: фигурами («draw») и картинкой
# («image»). Координаты — в пикселях снимка от левого верхнего угла протянутой области.
import json, math, os, shutil, struct, sys, time, zlib

RU = os.environ.get("HIKARI_LANG", "ru") == "ru"
params = {}


def send(o):
    print(json.dumps(o, ensure_ascii=False), flush=True)


def ruler(ev):
    """Линия с засечками и длиной в пикселях снимка."""
    (x0, y0), (x1, y1) = ev["from"], ev["to"]
    k, size, color = ev["scale"], ev["size"] * ev["scale"] / 2, ev["color"]
    dx, dy = x1 - x0, y1 - y0
    length = math.hypot(dx, dy) or 1
    nx, ny = -dy / length * 8 * k, dx / length * 8 * k
    draw = [{"line": [x0, y0, x1, y1], "size": size}]
    for x, y in ((x0, y0), (x1, y1)):
        draw.append({"line": [x - nx, y - ny, x + nx, y + ny], "size": size})
    text = f"{round(length)} px"
    h = 16 * k
    # высота знака — 16 точек, ширина не больше 9: плашка с запасом
    w = (len(text) * 9 + 12) * k
    tx, ty = (x0 + x1 - w) / 2, (y0 + y1 - h) / 2
    draw += [{"fill": [tx, ty - 3 * k, w, h + 6 * k], "color": "#0b0909e0"},
             {"frame": [tx, ty - 3 * k, w, h + 6 * k], "size": k, "color": color},
             {"text": text, "at": [tx + 6 * k, ty], "size": h, "color": "#ffffff"}]
    return {"draw": draw}


def stamp(ev):
    """Надпись в двойной рамке вокруг точки щелчка."""
    k = ev["scale"] * {2: 1, 4: 1.5, 8: 2.5}[ev["size"]]
    text = params.get("stamp") or "OK"
    h = 16 * k
    w = (len(text) * 9 + 20) * k
    x, y = -w / 2, -h / 2
    return {"draw": [
        {"frame": [x - 4 * k, y - 9 * k, w + 8 * k, h + 18 * k], "size": 2 * k},
        {"frame": [x, y - 5 * k, w, h + 10 * k], "size": k},
        {"text": text, "at": [x + 10 * k, y], "size": h},
    ]}


def write_png(path, w, h, pixel):
    """PNG с прозрачностью без сторонних библиотек."""
    rows = b"".join(b"\0" + b"".join(pixel(x, y) for x in range(w)) for y in range(h))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))


def hatch(ev):
    """Косая штриховка: полупрозрачная картинка рядом с присланным файлом."""
    on = bytes.fromhex(ev["color"][1:]) + b"\xd0"
    off = on[:3] + b"\x30"
    step = max(6, round(ev["size"] * 3 * ev["scale"]))
    out = ev["image"] + ".hatch.png"
    # узор повторяется: строку считаем один раз на сдвиг
    write_png(out, ev["w"], ev["h"], lambda x, y: on if (x + y) % (2 * step) < step else off)
    return {"image": out}


def markdown(ev):
    """Снимок — в свою папку, ссылка на него — в буфер."""
    folder = os.path.expanduser(params.get("folder") or "~/Pictures/Markdown")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, time.strftime("%Y-%m-%d_%H-%M-%S.png"))
    shutil.copyfile(ev["image"], path)  # присланный файл шелл сам сотрёт через 10 минут
    send({"copy": f"![{ev['w']}×{ev['h']}](<{path}>)"})
    send({"notify": {"title": "ссылка Markdown — в буфере" if RU else "Markdown link copied",
                     "body": path}})


TOOLS = {"ruler": ruler, "stamp": stamp, "hatch": hatch}

for line in sys.stdin:  # конец stdin — шелл выключил плагин
    ev = json.loads(line)
    kind = ev.get("event")
    if kind in ("start", "params"):
        params = ev.get("params", {})
    elif kind == "shot":
        try:
            send({"shot": ev["shot"], **TOOLS[ev["tool"]](ev)})
        except Exception as e:  # ошибка одной метки не должна уронить плагин
            send({"shot": ev["shot"], "error": str(e)})
            print(f"{ev['tool']}: {e!r}", file=sys.stderr, flush=True)
    elif kind == "shot_action":
        try:
            markdown(ev)
        except OSError as e:
            send({"notify": {"title": "Markdown", "body": str(e)}})
