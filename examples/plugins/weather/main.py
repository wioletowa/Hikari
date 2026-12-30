#!/usr/bin/env python3
# Погода с open-meteo.com. Сеть — только в своём потоке: stdin читаем без задержек.
import json, sys, threading, time, urllib.parse, urllib.request

lock, wake = threading.Lock(), threading.Event()
st = {"city": "", "net": False, "now": None, "days": [], "hours": [], "error": "", "hint": ""}


def send(obj):
    with lock:
        print(json.dumps(obj, ensure_ascii=False), flush=True)


def get(url, **q):
    with urllib.request.urlopen(url + "?" + urllib.parse.urlencode(q), timeout=10) as r:
        return json.load(r)


def icon(code):
    for upto, name in ((1, "sun"), (3, "cloudsun"), (48, "fog"), (67, "rain"), (77, "snow"), (82, "rain"), (86, "snow")):
        if code <= upto:
            return name
    return "storm"


def deg(t):
    return f"{round(t)}°".replace("-", "−")


def fetch():
    place = get("https://geocoding-api.open-meteo.com/v1/search", name=st["city"], count=1, language="ru").get("results")
    if not place:
        raise ValueError("город не найден")
    w = get("https://api.open-meteo.com/v1/forecast", latitude=place[0]["latitude"], longitude=place[0]["longitude"],
            current="temperature_2m,relative_humidity_2m,wind_speed_10m,weather_code", hourly="temperature_2m",
            daily="weather_code,temperature_2m_max,temperature_2m_min", timezone="auto", forecast_days=4, forecast_hours=24,
            wind_speed_unit="ms")
    st["now"], st["hours"] = w["current"], w["hourly"]["temperature_2m"]
    d = w["daily"]
    st["days"] = list(zip(d["time"], d["weather_code"], d["temperature_2m_max"], d["temperature_2m_min"]))


def forecast(days):
    n, h = st["now"], st["hours"]
    low, high = min(h), max(h)
    return [
        {"type": "text", "text": deg(n["temperature_2m"]), "size": "big"},
        {"type": "chart", "values": [0.1 + 0.8 * (t - low) / ((high - low) or 1) for t in h]},
        {"type": "rings", "items": [
            {"value": n["relative_humidity_2m"] / 100, "text": f"{n['relative_humidity_2m']}%", "label": "влажность"},
            {"value": n["wind_speed_10m"] / 20, "text": f"{round(n['wind_speed_10m'])}", "label": "ветер, м/с"}]},
    ] + [{"type": "row", "title": time.strftime("%d.%m", time.strptime(t, "%Y-%m-%d")), "icon": icon(c),
          "value": f"{deg(a)} / {deg(b)}"} for t, c, a, b in days]


def draw():
    if st["now"] is None:
        why = st["error"] or ("разреши интернет в настройках" if not st["net"] else "загружаю…")
        send({"bar": "temp", "text": "—", "icon": "cloud", "color": "dim"})
        ui = [{"type": "text", "text": why, "size": "small"}]
        send({"popup": "temp", "title": st["city"], "ui": ui})
        send({"widget": "card", "ui": [{"type": "text", "text": st["city"]}] + ui})
        send({"tile": "now", "text": "нет данных"})
        return
    n = st["now"]
    t, i = deg(n["temperature_2m"]), icon(n["weather_code"])
    send({"bar": "temp", "text": t, "icon": i, "color": "accent"})
    send({"tile": "now", "text": f"{st['city']}, {t}", "icon": i, "on": True})
    send({"widget": "card", "ui": [{"type": "text", "text": st["city"], "size": "small"}] + forecast([])})
    send({"popup": "temp", "title": st["city"], "text": "по данным open-meteo.com",
          "ui": forecast(st["days"][1:]) + [{"type": "button", "id": "refresh", "text": "обновить", "icon": "redo"}]})


def loop():
    while True:
        wake.wait(1800)
        wake.clear()
        if not st["net"] or not st["city"]:
            continue
        try:
            fetch()
            st["error"] = ""
        except Exception as e:
            st["error"] = f"не вышло: {e}"
            print(e, file=sys.stderr)
        draw()


threading.Thread(target=loop, daemon=True).start()
for line in sys.stdin:
    ev = json.loads(line)
    e = ev.get("event")
    if e in ("start", "params"):
        if e == "start":
            st["net"] = "network" in ev.get("granted", [])
        if ev["params"].get("city", "") != st["city"]:
            st["city"], st["now"] = ev["params"].get("city", ""), None
        draw()
        wake.set()
    elif e == "tile" or (e == "action" and ev.get("id") == "refresh"):
        wake.set()
