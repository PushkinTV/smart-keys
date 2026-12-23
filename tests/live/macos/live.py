# -*- coding: utf-8 -*-
"""Живая проверка в macOS: отдельная копия smart_keys, настоящее окно и настоящие клавиши.

    python3 tests/live/macos/live.py <pad> <папка для снимков экрана>

Те же случаи, что и в scripts/live_e2e_test.py для Windows, и то, что есть только в macOS.
Терминалу, из которого проверку запускают, нужно разрешение «Универсальный доступ». Код
выхода 0 — всё прошло.
"""
import json
import sys
import tempfile
import time

import stand
from stand import Checks, Copy, K, Pad, find, middle, shot, wait

PAD, SHOTS = sys.argv[1], sys.argv[2]
check = Checks()
WANT = "привет, сегодня хорошая погода, не знаю потому что в общем как "
TEXT = "првиет, сеглдня хорошая погода, незнаю потомучто вообщем как "


def typing(pad, mode):
    """То, что должно работать и в обычных программах, и в редакторах с терминалами."""
    def ok(what, got, want):
        check(f"{mode}: {what}", got, want)

    pad.fresh("ru")
    pad.keys("првиет, сеглдня хорошая погода ", "ru", 0.03)
    ok("обычный набор", pad.text(), "привет, сегодня хорошая погода ")

    pad.fresh("ru")
    pad.keys(TEXT, "ru", 0.004)
    ok("быстрый набор", pad.text(), WANT)

    for attempt in range(1, 4):
        pad.fresh("ru")
        pad.burst(TEXT, "ru")
        ok(f"залпом, раз {attempt}", pad.text(), WANT)

    for attempt in range(1, 4):
        pad.fresh("ru")
        pad.burst("Скинь Првиет, Маша! Првиет\nи ещё сеглдня ", "ru")
        ok(f"залпом с Shift и Enter, раз {attempt}", pad.text(), "Скинь Привет, Маша! Привет\nи ещё сегодня ")
        print("      самые долгие перерывы, мс:", pad.stalls())

    pad.fresh("en")
    pad.keys("ghbdtn rfr ltkf ", "en", 0.03)
    ok("чужая раскладка на ходу", pad.text(), "привет как дела ")
    ok("раскладка переключилась", pad.layout(), "ru")

    for attempt in range(1, 4):
        pad.fresh("en")
        pad.burst("ghbdtn! rfr ltkf ", "en")
        ok(f"чужая раскладка залпом, раз {attempt}", pad.text(), "привет! как дела ")

    pad.fresh("ru")
    pad.keys("скинь првиет\n", "ru", 0.03)
    ok("Enter", pad.text(), "скинь привет\n")

    pad.fresh("ru")
    pad.keys("скинь првиет", "ru")
    pad.held("shift", True)
    pad.key("enter", flags=stand.SHIFT)
    pad.held("shift", False)
    ok("Shift+Enter", pad.text(), "скинь привет\n")
    ok("Shift не залип", K.flags_down(), 0)

    pad.fresh("ru")
    pad.keys("скинь првиет ", "ru")
    pad.key("back")
    ok("Backspace сразу после замены", pad.text(), "скинь првиет ")

    # Второе слово закончил пробел, который сам ждал очереди за первой заменой.
    pad.fresh("ru")
    pad.burst("првиет сеглдня ", "ru")
    ok("две замены залпом", pad.text(), "привет сегодня ")
    pad.key("back")
    ok("и Backspace вернул вторую", pad.text(), "привет сеглдня ")

    pad.fresh("ru")
    pad.keys("вчера првиет ", "ru")
    pad.key(0, flags=K.FLAG["cmd"])
    pad.keys("да ", "ru")
    ok("⌘A сразу после замены", pad.text(), "да ")


def ordinary(pad, copy):
    pad.fresh("ru")
    pad.keys("Првиет, сеглдня хорошая погода ", "ru")
    check("опечатки настоящими клавишами", pad.text(), "Привет, сегодня хорошая погода ")

    pad.fresh("en")
    pad.keys("ghbdtn ", "en")
    check("чужая раскладка", pad.text(), "привет ")
    check("раскладка окна переключилась", pad.layout(), "ru")
    pad.keys("как дела ", "ru")
    check("дальше по-русски", pad.text(), "привет как дела ")

    pad.fresh("en")
    pad.keys("ghbdtn ", "en")
    time.sleep(0.2)
    pad.key("back")
    check("Backspace вернул слово", pad.text(), "ghbdtn ")
    check("и раскладку", pad.layout(), "en")

    pad.fresh("ru")
    pad.keys("руддщ цщкдв ", "ru")
    check("английские слова в русской раскладке", (pad.text(), pad.layout()), ("hello world ", "en"))

    pad.fresh("ru")
    pad.held("caps", True)
    pad.held("caps", False)
    for code, _ in K.strokes("привет сеглдня ", "ru"):
        pad.key(code, flags=K.FLAG["caps"])
    check("Caps Lock", pad.text(), "ПРИВЕТ СЕГЛДНЯ ")

    # Щёлкнули в начало строки: стирать «слева от курсора» больше нечего.
    pad.fresh("ru")
    pad.keys("вчера сег", "ru")
    pad.click(1, 8)
    pad.keys("лдня ", "ru")
    check("щелчок мышью", pad.text(), "лдня вчера сег")

    pad.fresh("ru")
    pad.keys("скинь првиет как ", "ru")
    for _ in "привет как ":
        pad.key("back")
    pad.keys("првиет ", "ru")
    check("набрал заново — не спорим", pad.text(), "скинь првиет ")

    pad.fresh("ru")
    pad.keys("скинь првие", "ru")
    pad.key("left")
    pad.key("right")
    pad.keys("т ", "ru")
    check("после стрелок не трогаем", pad.text(), "скинь првиет ")

    # Буква держится: macOS вместо повторов предлагает варианты, цифрой выбирают один.
    pad.fresh("en")
    pad.keys("caf", "en")
    pad.key(14, repeats=20, pause=1.5)
    pad.key(19, pause=0.6)
    accent = pad.text()
    pad.keys(" ok ", "en")
    check("буква с надстрочным знаком", (pad.text(), len(accent)), (accent + " ok ", 4))

    # Option+E ждёт букву и вместе с ней даёт один символ.
    pad.fresh("en")
    pad.keys("caf", "en")
    pad.key(14, flags=K.FLAG["option"])
    pad.keys("e ghbdtn ", "en")
    check("мёртвая клавиша", pad.text(), "café привет ")


def password(pad):
    # Русскую раскладку macOS в таком поле сама меняет на английскую.
    pad.fresh("en", "secret")
    pad.keys("ghbdtn rfr ltkf ", "en")
    check("поле пароля", pad.text("secret"), "ghbdtn rfr ltkf ")
    # Из поля пароля вернулись без щелчка и Tab: исправление перед ним отменять уже поздно.
    pad.fresh("ru")
    pad.keys("скинь првиет ", "ru")
    pad.ask("focus secret")
    pad.keys("парольп", "ru", 0.1)
    time.sleep(0.6)
    pad.ask("focus text")
    pad.key("back")
    check("Backspace после поля пароля стирает, а не возвращает слово", "првиет" in pad.text(), False)


def apple_layout(pad):
    """«Русская» от Apple: запятая у неё на ⇧6, а вопрос там же, где в английской."""
    pad.enable("en", "ru-apple")
    pad.fresh("ru-apple")
    pad.keys("првиет сеглдня ", "ru")
    check("раскладка «Русская» от Apple", pad.text(), "привет сегодня ")
    pad.fresh("en")
    pad.keys("ghbdtn^ rfr ltkf? ", "en")
    check("её знаки из английской раскладки", (pad.text(), pad.layout()), ("привет, как дела? ", "ru-apple"))
    pad.enable("en", "ru")


def two_english(pad):
    """Английских раскладок включено две: возвращаться надо к той, с которой печатали."""
    pad.enable("en", "en-us", "ru")
    for lang in ("en-us", "en"):
        pad.fresh(lang)
        pad.keys("ghbdtn ", "en")
        switched = pad.layout()
        pad.key("back")
        check(f"две английские раскладки, вернулись к {lang}", (switched, pad.text(), pad.layout()), ("ru", "ghbdtn ", lang))
    pad.enable("en", "ru")


def system_autocorrect(pad):
    """Автозамена самой macOS у всех включена; вместе они не должны портить текст. Первую
    букву предложения она сама делает большой."""
    pad.ask("smart on")
    pad.fresh("ru")
    pad.keys("Првиет, сеглдня хорошая погода ", "ru", 0.05)
    check("вместе с автозаменой macOS", pad.text(), "Привет, сегодня хорошая погода ")
    pad.fresh("en")
    pad.keys("ghbdtn rfr ltkf ", "en", 0.05)
    check("вместе с автозаменой macOS, чужая раскладка", pad.text().lower(), "привет как дела ")
    pad.ask("smart off")


def hotkey(pad):
    combo = K.FLAG["ctrl"] | K.FLAG["option"]

    def typed():
        pad.fresh("ru")
        pad.keys("првиет ", "ru")
        return pad.text()

    pad.fresh("ru")
    pad.key(35, flags=combo, pause=0.3)
    check("горячая клавиша не печатает", pad.text(), "")
    check("пауза с клавиатуры", typed(), "првиет ")
    pad.key(35, flags=combo, repeats=5, pause=0.3)
    check("включено снова, повторы не считаются", typed(), "привет ")


def icon(pad, copy):
    got = wait(lambda: [e for e in find(pad.ask(f"tree {copy.pid}"), Role="AXMenuBarItem") if e.get("at")], 5)
    return got[0] if got else None


def menu(pad, copy):
    """Версия 1.0 для Windows падала: открытое меню и любая клавиша."""
    item = icon(pad, copy)
    check("иконка в строке меню", bool(item), True)
    if not item:
        print(json.dumps(pad.ask(f"tree {copy.pid}"), ensure_ascii=False)[:3000])
        return
    pad.fresh("ru")
    pad.keys("скинь при", "ru")
    K.click(*middle(item), right=True)
    titles = wait(lambda: [e.get("Title") for e in find(pad.ask(f"tree {copy.pid}"), Role="AXMenuItem")], 5)
    shot(SHOTS, "menu")
    print("   меню:", titles)
    check("меню открылось", "Настройки…" in (titles or []), True)
    pad.keys("ывап", "ru")
    time.sleep(0.2)
    K.press(K.KEY["esc"])
    time.sleep(0.4)
    check("меню открыто, нажаты клавиши: жива", copy.alive(), True)
    pad.fresh("ru")
    pad.keys("првиет ", "ru")
    check("после меню продолжает работать", pad.text(), "привет ")


def warning(pad, copy):
    pad.fresh("en")
    pad.keys("key AKIAIOSFODNN7EXAMPLE and more ", "en", 0.02)
    time.sleep(0.4)
    shot(SHOTS, "secret")
    texts = [e.get("Value") for e in find(pad.ask(f"tree {copy.pid}"), Role="AXStaticText")]
    print("   сообщение:", texts)
    check("предупреждение о секрете", any("секрет" in (t or "") for t in texts), True)
    check("набор при этом не прервался", pad.text(), "key AKIAIOSFODNN7EXAMPLE and more ")


def saving(pad, copy):
    """Дважды возвращённое слово запоминается, а правки в файле подхватываются сами."""
    for _ in range(2):
        pad.fresh("ru")
        pad.keys("незнаю ", "ru")
        pad.key("back")
        pad.keys("да ", "ru")
    got = wait(lambda: "незнаю" in copy.config().get("user_words", []), 5)
    check("слово, которое дважды вернули, записано", got, True)
    config = copy.config()
    config["enabled"] = False
    copy.path.write_text(json.dumps(config, ensure_ascii=False), encoding="utf-8")
    time.sleep(11)
    pad.fresh("ru")
    pad.keys("првиет ", "ru")
    check("правка в файле подхвачена", pad.text(), "првиет ")


def main():
    pad = Pad(PAD)
    passes = [("обычная программа", {}, True), ("редактор", dict(prose_only_processes=["pad"]), False)]
    try:
        for mode, config, everything in passes:
            with tempfile.TemporaryDirectory(prefix="smart_keys_live_") as folder:
                copy = Copy(folder, **config)
                try:
                    typing(pad, mode)
                    if everything:
                        for part in (lambda: ordinary(pad, copy), lambda: password(pad), lambda: apple_layout(pad),
                                     lambda: two_english(pad), lambda: system_autocorrect(pad), lambda: hotkey(pad),
                                     lambda: menu(pad, copy), lambda: warning(pad, copy), lambda: saving(pad, copy)):
                            part()
                    for tap in K.taps(copy.pid):
                        print(f"   перехватчик держит событие: в среднем {tap.avg_us / 1000:.2f} мс, "
                              f"дольше всего {tap.max_us / 1000:.1f} мс")
                    check(f"{mode}: журнал сбоев пуст", copy.crash_log(), "")
                    check(f"{mode}: программа жива", copy.alive(), True)
                finally:
                    copy.close()
    except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
        shot(SHOTS, "failure")
        check("сценарий дошёл до конца", repr(why), "да")
    finally:
        pad.close()
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
