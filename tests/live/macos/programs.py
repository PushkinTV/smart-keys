# -*- coding: utf-8 -*-
"""Живая проверка в настоящих программах: TextEdit, браузеры и VS Code.

    python3 tests/live/macos/programs.py <pad> <папка для снимков экрана>

Программы, которых на машине нет, пропускаются. Что вышло на странице, рассказывает она
сама, в TextEdit текст читаем так же, как программы для незрячих, в VS Code — из файла.
Меняет настройки macOS, поэтому годится только для одноразовой машины.
"""
import re
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from socketserver import ThreadingTCPServer

from stand import Checks, Copy, K, Pad, find, run, shot, steady, wait

PAD, SHOTS = sys.argv[1], sys.argv[2]
CMD = K.FLAG["cmd"]
PAGE = """<!doctype html><meta charset=utf-8><title>SmartKeys</title>
<textarea id=t autofocus style="width:90%;height:300px;font-size:20px"></textarea>
<script>
  let changed = true;
  t.oninput = () => { changed = true; };
  (async () => {
    for (;;) {
      if (changed) {
        changed = false;
        await fetch('/', {method: 'POST', body: t.value});
      }
      await new Promise(done => setTimeout(done, 50));
    }
  })();
  setInterval(() => document.activeElement === t || t.focus(), 200);
</script>"""
check = Checks()


class Site(BaseHTTPRequestHandler):
    """Отдаёт страницу с полем и запоминает, что в нём набрано."""
    text = None

    def do_GET(self):
        self.answer(PAGE.encode())

    def do_POST(self):
        Site.text = self.rfile.read(int(self.headers["Content-Length"])).decode()
        self.answer(b"")

    def answer(self, body):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def in_front(pad, name):
    """Ждёт, пока программа выйдет вперёд, и разрешает в неё печатать."""
    front = wait(lambda: (f := pad.ask("frontmost"))["id"].lower() == name and f, 40, 0.5)
    assert front, f"{name} не вышла вперёд: {pad.ask('frontmost')}"
    pad.target = front["pid"]
    time.sleep(2)


def typed(pad, read, text, lang, want, pause=0.03, burst=False, groups=None):
    """Печатает в пустое поле и возвращает то, что вышло. Большая программа на медленной машине
    иногда замирает посреди слова, поэтому нужного текста ждём долго; но таким он должен и
    остаться."""
    pad.key(K.EN["a"], flags=CMD, pause=0.15)
    pad.key("back", pause=0.15)
    pad.select(lang)
    time.sleep(0.3)
    if groups:
        pad.overlapped(re.findall(groups, text), lang, pause)
    elif burst:
        pad.burst(text, lang)
    else:
        pad.keys(text, lang, pause)
    start = time.time()
    if wait(lambda: (read() or "").lower() == want.lower(), 6) and time.time() - start > 1:
        print(f"   ответила через {time.time() - start:.1f} с")
    return steady(read, 6)


def fast(pad, name, read, how, text, lang, want, **options):
    """Быстрый набор. Если вышло не то, смотрим, не путает ли программа сама и правильный текст,
    набранный так же: в нём SmartKeys ничего не меняет."""
    got = typed(pad, read, text, lang, want, **options)
    check(f"{name}: {how}", got, want)
    if got != want:
        alone = [typed(pad, read, want, "ru", want, **options) for _ in range(5)]
        print("   правильный текст, набранный так же:", alone)


def system_autocorrect(on):
    for name in ("NSAutomaticSpellingCorrectionEnabled", "NSAutomaticCapitalizationEnabled",
                 "WebAutomaticSpellingCorrectionEnabled"):
        run("defaults", "write", "-g", name, "-bool", str(on).lower())


def with_system_autocorrect(pad, name, read):
    """Автозамена самой macOS у всех включена и тоже исправляет слова, а первую букву
    делает большой."""
    print("   автозамена macOS включена")
    want = "Привет, сегодня хорошая погода "
    check(f"{name}: опечатки", typed(pad, read, "Првиет, сеглдня хорошая погода ", "ru", want), want)
    want = "привет как дела "
    check(f"{name}: чужая раскладка", typed(pad, read, "ghbdtn rfr ltkf ", "en", want).lower(), want)
    want = "привет сегодня не знаю как "
    check(f"{name}: быстрый набор", typed(pad, read, "првиет сеглдня незнаю как ", "ru", want, 0.01).lower(), want)


def without_it(pad, name, read, code=False):
    print("   автозамена macOS выключена")
    want = "Привет, сегодня хорошая погода "
    check(f"{name}: опечатки", typed(pad, read, "Првиет, сеглдня хорошая погода ", "ru", want), want)
    want = "привет как дела "
    check(f"{name}: чужая раскладка", typed(pad, read, "ghbdtn rfr ltkf ", "en", want), want)
    for how, options in [("последняя буква вместе с пробелом", {"groups": r"\w |\w"}),
                         ("пробел вместе с первой буквой", {"groups": r" \w|\w| "}),
                         ("залпом", {"burst": True})]:
        for attempt in range(1, 4):
            fast(pad, name, read, f"{how}, раз {attempt}", "првиет сеглдня незнаю как ", "ru",
                 "привет сегодня не знаю как ", **options)
            fast(pad, name, read, f"{how}, чужая раскладка, раз {attempt}", "ghbdtn rfr ltkf ", "en",
                 "привет как дела ", **options)
    if code:
        want = "git comit -m fix npm runn dev "
        check(f"{name}: код не тронут", typed(pad, read, want, "en", want), want)
    typed(pad, read, "скинь првиет ", "ru", "скинь привет ")
    pad.key("back")
    wait(lambda: read() == "скинь првиет ", 6)
    check(f"{name}: Backspace вернул слово", steady(read), "скинь првиет ")


# ── Программы: открыть и научиться читать, что в них набрано ────────────────

def text_edit(pad, folder, _):
    file = folder / f"проверка {time.time_ns()}.txt"
    file.write_text("", encoding="utf-8")
    subprocess.run(["open", "-a", "TextEdit", file], check=True)
    in_front(pad, "com.apple.textedit")

    def read():
        areas = find(pad.ask(f"tree {pad.target}"), Role="AXTextArea")
        return areas[0].get("Value", "") if areas else None

    return read


def browser(app, bundle, *flags):
    def start(pad, folder, address):
        Site.text = None
        own = [flag.format(folder / app) for flag in flags]
        # На новой машине первая страница иногда так и остаётся недогруженной.
        for _ in range(3):
            subprocess.run(["open", "-a", app, *(["--args", *own] if own else []), address], check=True)
            in_front(pad, bundle)
            if wait(lambda: Site.text is not None, 40):
                return lambda: Site.text
        raise AssertionError("страница не открылась")

    return start


def code(pad, folder, _):
    file, data = folder / "заметка.md", folder / "code"
    file.write_text("", encoding="utf-8")
    (data / "User").mkdir(parents=True)
    # Подсказки редактора сами дописывают слова и только спутали бы проверку.
    (data / "User/settings.json").write_text(
        '{"files.autoSave": "afterDelay", "files.autoSaveDelay": 100, "editor.quickSuggestions": false,'
        '"editor.wordBasedSuggestions": "off", "workbench.startupEditor": "none",'
        '"security.workspace.trust.enabled": false, "update.mode": "none", "telemetry.telemetryLevel": "off"}',
        encoding="utf-8")
    subprocess.run(["open", "-a", "Visual Studio Code", "--args", "--user-data-dir", data, "--disable-extensions",
                    "--skip-welcome", "--skip-release-notes", file], check=True)
    in_front(pad, "com.microsoft.vscode")
    time.sleep(6)
    return lambda: file.read_text(encoding="utf-8")


def firefox(pad, folder, address):
    """С чистым профилем Firefox сначала знакомится и просит принять условия. А ещё он сам себя
    обновляет: следующий запуск начался бы с перезапуска."""
    for key in ("EnterprisePoliciesEnabled", "DisableAppUpdate"):
        run("defaults", "write", "org.mozilla.firefox", key, "-bool", "true")
    profile = folder / "Firefox"
    profile.mkdir(exist_ok=True)
    quiet = {"browser.preonboarding.enabled": "false", "termsofuse.bypassNotification": "true",
             "datareporting.policy.dataSubmissionPolicyBypassNotification": "true",
             "browser.aboutwelcome.enabled": "false", "browser.shell.checkDefaultBrowser": "false"}
    (profile / "user.js").write_text("".join(f'user_pref("{k}", {v});\n' for k, v in quiet.items()))
    return browser("Firefox", "org.mozilla.firefox", "-no-remote", "-profile", "{}")(pad, folder, address)


CHROME_FLAGS = ("--no-first-run", "--no-default-browser-check", "--user-data-dir={}")
PROGRAMS = {
    "TextEdit": text_edit,
    "Safari": browser("Safari", "com.apple.safari"),
    "Google Chrome": browser("Google Chrome", "com.google.chrome", *CHROME_FLAGS),
    "Firefox": firefox,
    "Visual Studio Code": code,
}


def visit(pad, folder, address, name, checks, **options):
    """Открывает программу, проверяет и закрывает."""
    place = [p for p in (Path("/Applications"), Path("/System/Applications")) if (p / f"{name}.app").exists()]
    if not place:
        print(f"   {name}: нет на этой машине")
        return
    print("   версия", run("defaults", "read", place[0] / f"{name}.app/Contents/Info", "CFBundleShortVersionString"))
    # Иначе macOS сначала спросит, открывать ли скачанную программу.
    run("sudo", "xattr", "-dr", "com.apple.quarantine", place[0] / f"{name}.app")
    try:
        read = PROGRAMS[name](pad, folder, address)
        # Окно уже есть, а печатать в него ещё рано.
        assert wait(lambda: (typed(pad, read, "да ", "ru", "да ") or "").lower() == "да ", 30), "не принимает нажатия"
        checks(pad, name, read, **options)
    except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
        check(f"{name}: сценарий дошёл до конца", repr(why), "да")
    shot(SHOTS, f"program_{checks.__name__}_{name.split()[0].lower()}")
    quitting = subprocess.Popen(["osascript", "-e", f'quit app "{name}" saving no'], stderr=subprocess.DEVNULL)
    if not wait(lambda: quitting.poll() is not None, 10):
        quitting.kill()


def main():
    server = ThreadingTCPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    address = f"http://127.0.0.1:{server.server_address[1]}/"
    pad = Pad(PAD)
    with tempfile.TemporaryDirectory(prefix="smart_keys_live_", ignore_cleanup_errors=True) as folder:
        folder = Path(folder)
        copy = Copy(folder)
        try:
            system_autocorrect(True)
            for name in ("TextEdit", "Safari"):
                visit(pad, folder, address, name, with_system_autocorrect)
            system_autocorrect(False)
            for name in PROGRAMS:
                visit(pad, folder, address, name, without_it, **({"code": True} if name.startswith("Visual") else {}))
            check("журнал сбоев пуст", copy.crash_log(), "")
            check("программа жива", copy.alive(), True)
        finally:
            copy.close()
            pad.close()
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
