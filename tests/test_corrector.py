import pytest

from smart_keys.corrector import SmartCorrector, SymSpellIndex, weighted_damerau


def make_index(lang: str, words: dict[str, int]) -> SymSpellIndex:
    idx = SymSpellIndex(lang, max_dist=2)
    for word, freq in words.items():
        idx.add_word(word, freq)
    return idx


def make_corrector() -> SmartCorrector:
    ru = make_index(
        "ru",
        {
            "привет": 1000,
            "сегодня": 500,
            "хорошо": 800,
            "ёжик": 200,
            "мир": 300,
            "дом": 100,
            "юбка": 100,
        },
    )
    en = make_index("en", {"hello": 1000, "world": 300, "test": 200})
    return SmartCorrector(ru, en)


class TestWeightedDamerau:
    def test_identical_words(self):
        assert weighted_damerau("привет", "привет", "ru") == 0.0

    def test_transposition(self):
        assert weighted_damerau("првиет", "привет", "ru") == pytest.approx(0.55)
        assert weighted_damerau("hlelo", "hello", "en") == pytest.approx(0.55)

    def test_adjacent_key_substitution(self):
        assert weighted_damerau("сеглдня", "сегодня", "ru") == pytest.approx(0.65)

    def test_double_letter_deletion(self):
        assert weighted_damerau("приввет", "привет", "ru") == pytest.approx(0.7)

    def test_russian_e_yo_substitution(self):
        assert weighted_damerau("ежик", "ёжик", "ru") == pytest.approx(0.1)

    def test_non_adjacent_substitution_is_expensive(self):
        assert weighted_damerau("дом", "дым", "ru") == pytest.approx(1.5)

    def test_single_insertion_cost(self):
        assert weighted_damerau("привет", "привета", "ru") == pytest.approx(0.95)

    def test_large_length_difference_returns_99(self):
        assert weighted_damerau("abc", "abcdef", "en") == 99.0


class TestSymSpellIndex:
    def test_add_word_normalizes_and_keeps_max_frequency(self):
        idx = SymSpellIndex("ru")
        idx.add_word("  Привет ", 10)
        idx.add_word("привет", 5)
        assert idx.contains("привет") is True
        assert idx.contains("ПРИВЕТ") is True
        assert idx.words["привет"] == 10
        idx.add_word("привет", 50)
        assert idx.words["привет"] == 50

    def test_add_word_ignores_too_short_words(self):
        idx = SymSpellIndex("ru")
        idx.add_word("", 10)
        idx.add_word("a", 10)
        idx.add_word("  ", 10)
        assert idx.words == {}
        idx.add_word("да", 7)
        assert idx.words == {"да": 7}
        assert idx.deletes == {}

    def test_best_match_exact(self):
        idx = make_index("ru", {"привет": 1000})
        assert idx.best_match("привет") == ("привет", 0.0, 1000)
        assert idx.best_match("ПРИВЕТ") == ("привет", 0.0, 1000)

    def test_best_match_too_short_returns_none(self):
        idx = make_index("en", {"hello": 100})
        assert idx.best_match("hi") is None

    def test_best_match_transposition(self):
        idx = make_index("ru", {"привет": 1000})
        match = idx.best_match("првиет")
        assert match is not None
        cand, cost, freq = match
        assert cand == "привет"
        assert cost == pytest.approx(0.55)
        assert freq == 1000

    def test_best_match_adjacent_key_typo(self):
        idx = make_index("ru", {"сегодня": 500})
        match = idx.best_match("сеглдня")
        assert match is not None
        assert match[0] == "сегодня"
        assert match[1] == pytest.approx(0.65)

    def test_best_match_double_letter_typo(self):
        idx = make_index("ru", {"привет": 1000})
        match = idx.best_match("приввет")
        assert match is not None
        assert match[0] == "привет"
        assert match[1] == pytest.approx(0.7)

    def test_best_match_e_yo_typo(self):
        idx = make_index("ru", {"ёжик": 200})
        match = idx.best_match("ежик")
        assert match is not None
        assert match[0] == "ёжик"
        assert match[1] == pytest.approx(0.1)

    def test_best_match_no_candidate(self):
        idx = make_index("ru", {"привет": 1000})
        assert idx.best_match("слона") is None

    def test_load_file(self, tmp_path):
        path = tmp_path / "dict.txt"
        path.write_text("привет 100\nмир 50\nкол\n", encoding="utf-8")
        idx = SymSpellIndex("ru")
        loaded = idx.load_file(path)
        assert loaded == 3
        assert idx.words["привет"] == 100
        assert idx.words["мир"] == 50
        assert idx.words["кол"] == 1

    def test_load_file_limit(self, tmp_path):
        path = tmp_path / "dict.txt"
        path.write_text("один 10\nдва 20\nтри 30\n", encoding="utf-8")
        idx = SymSpellIndex("ru")
        loaded = idx.load_file(path, limit=2)
        assert loaded == 2
        assert idx.contains("один")
        assert idx.contains("два")
        assert not idx.contains("три")

    def test_load_missing_file_returns_zero(self, tmp_path):
        idx = SymSpellIndex("ru")
        assert idx.load_file(tmp_path / "missing.txt") == 0


class TestSmartCorrector:
    def test_skips_empty_and_short_words(self):
        c = make_corrector()
        assert c.correct("", set()) is None
        assert c.correct("да", set()) is None
        assert c.correct("я", set()) is None

    def test_skips_words_shorter_than_min_len_parameter(self):
        c = make_corrector()
        assert c.correct("првиет", set(), min_len=10) is None

    @pytest.mark.parametrize("word", ["API", "МЭИ", "GPU", "МГУ"])
    def test_skips_uppercase_abbreviations(self, word):
        c = make_corrector()
        assert c.correct(word, set()) is None

    @pytest.mark.parametrize(
        "word",
        ["abc123", "foo_bar", "a/b", "a@b", "a:b", "a\\b", "слово1слово"],
    )
    def test_skips_digits_and_special_character_words(self, word):
        c = make_corrector()
        assert c.correct(word, set()) is None

    def test_skips_user_whitelist(self):
        c = make_corrector()
        assert c.correct("првиет", {"првиет"}) is None
        assert c.correct("ghbdtn", {"ghbdtn"}) is None

    def test_known_word_is_unchanged(self):
        c = make_corrector()
        assert c.correct("привет", set()) is None
        assert c.correct("hello", set()) is None

    def test_mixed_script_is_ignored(self):
        c = make_corrector()
        assert c.correct("привet", set()) is None

    def test_typo_correction_lowercase(self):
        c = make_corrector()
        result = c.correct("првиет", set())
        assert result is not None
        assert result.original == "првиет"
        assert result.corrected == "привет"
        assert result.kind == "typo"

    def test_typo_correction_preserves_title_case(self):
        c = make_corrector()
        result = c.correct("Првиет", set())
        assert result is not None
        assert result.corrected == "Привет"
        assert result.kind == "typo"

    def test_typo_correction_e_yo(self):
        c = make_corrector()
        result = c.correct("ежик", set())
        assert result is not None
        assert result.corrected == "ёжик"
        assert result.kind == "typo"

    @pytest.mark.parametrize(
        ("word", "expected"),
        [
            ("ghbdtn", "привет"),
            ("Ghbdtn", "Привет"),
            ("[jhjij", "хорошо"),
            (".,rf", "юбка"),
        ],
    )
    def test_layout_switch_en_to_ru(self, word, expected):
        c = make_corrector()
        result = c.correct(word, set())
        assert result is not None
        assert result.corrected == expected
        assert result.kind == "layout"

    def test_layout_switch_ru_to_en(self):
        c = make_corrector()
        result = c.correct("руддщ", set())
        assert result is not None
        assert result.corrected == "hello"
        assert result.kind == "layout"

        titled = c.correct("Руддщ", set())
        assert titled is not None
        assert titled.corrected == "Hello"
        assert titled.kind == "layout"

    def test_layout_switch_disabled(self):
        c = make_corrector()
        assert c.correct("ghbdtn", set(), layout_switch=False) is None
        assert c.correct("руддщ", set(), layout_switch=False) is None

    def test_autocorrect_disabled(self):
        c = make_corrector()
        assert c.correct("првиет", set(), autocorrect=False) is None
        # Переключение раскладки при этом продолжает работать
        result = c.correct("ghbdtn", set(), autocorrect=False)
        assert result is not None
        assert result.corrected == "привет"
        assert result.kind == "layout"

    def test_both_flags_disabled(self):
        c = make_corrector()
        assert c.correct("првиет", set(), autocorrect=False, layout_switch=False) is None
        assert c.correct("ghbdtn", set(), autocorrect=False, layout_switch=False) is None

    def test_known_primary_word_wins_over_layout_switch(self):
        ru = make_index("ru", {"привет": 1000, "руддщ": 10})
        en = make_index("en", {"hello": 1000, "ghbdtn": 10})
        c = SmartCorrector(ru, en)
        assert c.correct("ghbdtn", set()) is None
        assert c.correct("руддщ", set()) is None
