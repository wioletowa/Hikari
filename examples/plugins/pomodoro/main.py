#!/usr/bin/env python3
# Виджет «помодоро»: левый щелчок — пуск и пауза, средний — следующий этап, правый — сброс.
import json, os, sys, threading, time

RU = os.environ.get("HIKARI_LANG", "ru") == "ru"
lock = threading.RLock()
wake = threading.Event()
st = {"rest": False, "run": False, "left": 25 * 60.0, "at": 0.0, "done": 0,
      "work_min": 25, "rest_min": 5}


def tr(ru, en):
    return ru if RU else en


def send(o):
    print(json.dumps(o, ensure_ascii=False), flush=True)


def total():
    return (st["rest_min"] if st["rest"] else st["work_min"]) * 60


def left():
    """Сколько осталось: по часам, а не по числу тиков, — сон и паузы не сбивают отсчёт."""
    return max(0.0, st["left"] - (time.monotonic() - st["at"] if st["run"] else 0))


def pause():
    st["left"], st["run"] = left(), False


def begin(rest, run):
    st.update(rest=rest, run=run, at=time.monotonic())
    st["left"] = float(total())


def draw():
    s = int(left() + 0.999)
    stage = tr("отдых", "rest") if st["rest"] else tr("работа", "work")
    if not st["run"]:
        stage += tr(" · пауза", " · paused")
    send({"widget": "timer", "title": stage, "text": f"{s // 60:02}:{s % 60:02}",
          "lines": [tr(f"кругов: {st['done']}", f"rounds: {st['done']}")],
          "value": 1 - left() / total(),
          "color": "ok" if st["rest"] else "accent"})


def ticker():
    while True:
        # на паузе не просыпаемся вовсе
        wake.wait()
        with lock:
            if st["run"] and left() <= 0:
                was_rest = st["rest"]
                st["done"] += 0 if was_rest else 1
                begin(not was_rest, True)
                send({"notify": {
                    "title": tr("Помодоро", "Pomodoro"),
                    "body": tr("пора работать", "back to work") if was_rest
                            else tr("пора отдохнуть", "time for a break")}})
            draw()
            if not st["run"]:
                wake.clear()
        time.sleep(1)


def main():
    threading.Thread(target=ticker, daemon=True).start()
    for line in sys.stdin:  # конец stdin — шелл выключил плагин
        ev = json.loads(line)
        kind = ev.get("event")
        with lock:
            if kind in ("start", "params"):
                p = ev.get("params", {})
                fresh = not st["run"] and left() == total()
                st["work_min"], st["rest_min"] = int(p.get("work", 25)), int(p.get("rest", 5))
                if fresh or kind == "start":
                    begin(st["rest"], False)
                elif st["left"] > total():
                    begin(st["rest"], st["run"])
            elif kind == "click":
                button = ev.get("button")
                if button == "right":
                    st["done"] = 0
                    begin(False, False)
                elif button == "middle":
                    begin(not st["rest"], st["run"])
                elif st["run"]:
                    pause()
                else:
                    st.update(run=True, at=time.monotonic())
            draw()
            if st["run"]:
                wake.set()


main()
