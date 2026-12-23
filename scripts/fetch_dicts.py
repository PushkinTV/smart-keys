# -*- coding: utf-8 -*-
"""Скачивает открытые источники, из которых собираются словари SmartKeys.

    python scripts/fetch_dicts.py          # ~80 МБ загрузки, на диске ~200 МБ в dictionaries/raw
    cargo run --release --bin build_dicts  # собрать dictionaries/ru.skd и en.skd

Что уже скачано, второй раз не качается. Нужны Python 3.9+ и pip.

| Файл                    | Источник                                   | Лицензия        |
|-------------------------|--------------------------------------------|-----------------|
| ru_full, en_full        | FrequencyWords (частоты по OpenSubtitles)  | CC BY-SA 4.0    |
| oc_forms                | OpenCorpora, все формы слов (из pymorphy3) | CC BY-SA 3.0    |
| rus_sentences           | Tatoeba, частые сочетания слов             | CC BY 2.0       |
| en_US.dic, en_US.aff    | Hunspell en_US (SCOWL)                     | MIT и BSD       |
| en_terms                | cspell-dicts, слова программистов          | MIT             |
"""
import bz2
import re
import subprocess
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

FREQ = "https://raw.githubusercontent.com/hermitdave/FrequencyWords/master/content/2018/"
HUNSPELL = "https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en/"
TATOEBA = "https://downloads.tatoeba.org/exports/per_language/rus/rus_sentences.tsv.bz2"
CSPELL = "https://raw.githubusercontent.com/streetsidesoftware/cspell-dicts/main/dictionaries/"
CSPELL_FILES = """
software-terms/dict/softwareTerms.txt software-terms/dict/coding-compound-terms.txt
software-terms/dict/computing-acronyms.txt software-terms/dict/networkingTerms.txt
software-terms/dict/software-tools.txt companies/dict/companies.txt python/dict/python-common.txt
python/src/python/python.txt cpp/src/stdlib-c.txt cpp/src/stdlib-cmath.txt cpp/src/stdlib-cpp.txt
cpp/src/lang-keywords.txt rust/dict/crates.txt rust/dict/rust.txt docker/dict/docker-words.txt
git/dict/git-terms.txt k8s/dict/k8s.txt css/dict/css.txt latex/dict/latex.txt
powershell/dict/powershell.txt data-science/dict/data-science.txt fullstack/dict/fullstack.txt
shell/dict/shell-all-words.txt sql/src/common-terms.txt sql/src/sql.txt google/dict/google.txt
""".split()
PYMORPHY = ["pymorphy3==2.0.6", "pymorphy3-dicts-ru==2.4.417150.4580142", "dawg2-python==0.9.0", "typing_extensions"]

READ_FORMS = """
import sys
sys.path.insert(0, sys.argv[1])
import pymorphy3
words = set(pymorphy3.MorphAnalyzer().dictionary.words.iterkeys())
good = sorted(w for w in words if all("а" <= c <= "я" or c in "ё-" for c in w))
open(sys.argv[2], "w", encoding="utf-8", newline="\\n").write("\\n".join(good) + "\\n")
"""


def download(url: str) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": "smart-keys-dictionaries"})
    with urllib.request.urlopen(request, timeout=120) as answer:
        return answer.read()


def opencorpora(target: Path) -> None:
    lib = target.parent / "py"
    pip = [sys.executable, "-m", "pip", "install", "--quiet", "--disable-pip-version-check", "--no-deps"]
    subprocess.run(pip + ["--upgrade", "--target", str(lib)] + PYMORPHY, check=True)
    subprocess.run([sys.executable, "-c", READ_FORMS, str(lib), str(target)], check=True)


def terms(target: Path) -> None:
    words = set()
    with ThreadPoolExecutor(6) as pool:
        texts = pool.map(lambda name: download(CSPELL + name).decode("utf-8"), CSPELL_FILES)
        for name, text in zip(CSPELL_FILES, texts):
            # «verbCase» нам не нужен: такие слова программа и так не трогает. А «GitHub» и
            # «PowerShell» из списков названий — нужны.
            names = name.startswith(("software-terms", "companies"))
            shape = r"[A-Za-z]+" if names else r"[A-Za-z][a-z]*(?:['-][a-z]+)*|[A-Z]+"
            for line in text.splitlines():
                line = line.split("#")[0].strip()
                if line and line[0] not in "!~":
                    found = (w.strip("*+") for w in line.split())
                    words.update(w.lower() for w in found if 2 <= len(w) <= 24 and re.fullmatch(shape, w))
    target.write_text("\n".join(sorted(words)) + "\n", encoding="utf-8", newline="\n")


def save(url: str, unpack=bytes):
    return lambda target: target.write_bytes(unpack(download(url)))


SOURCES = {
    "ru_full.txt": save(FREQ + "ru/ru_full.txt"),
    "en_full.txt": save(FREQ + "en/en_full.txt"),
    "oc_forms.txt": opencorpora,
    "rus_sentences.tsv": save(TATOEBA, bz2.decompress),
    "en_US.dic": save(HUNSPELL + "index.dic"),
    "en_US.aff": save(HUNSPELL + "index.aff"),
    "en_terms.txt": terms,
}


def main() -> None:
    raw = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent / "dictionaries" / "raw"
    raw.mkdir(parents=True, exist_ok=True)
    for name, fetch in SOURCES.items():
        target = raw / name
        if target.exists():
            print(f"{name}: уже есть")
            continue
        # Сначала во временный файл: оборванная загрузка не притворится готовой.
        part = raw / (name + ".part")
        fetch(part)
        part.replace(target)
        print(f"{name}: {target.stat().st_size / 1e6:.1f} МБ")
    print("Готово. Дальше: cargo run --release --bin build_dicts")


if __name__ == "__main__":
    main()
