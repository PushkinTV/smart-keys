import pytest

from smart_keys.keyboard_geo import (
    detect_script,
    is_adjacent,
    key_distance,
    preserve_case,
    switch_layout,
)


class TestKeyDistance:
    def test_same_key_is_zero(self):
        assert key_distance("a", "a", "en") == 0.0
        assert key_distance("А", "а", "ru") == 0.0

    def test_case_insensitive(self):
        assert key_distance("A", "s", "en") == pytest.approx(1.0)

    def test_horizontal_neighbors(self):
        assert key_distance("a", "s", "en") == pytest.approx(1.0)
        assert key_distance("q", "w", "en") == pytest.approx(1.0)

    def test_row_offset_diagonal(self):
        # a находится в ряду со смещением 0.75, w — 0.5, расстояние hypot(0.75, 1)
        assert key_distance("a", "w", "en") == pytest.approx(1.25)

    def test_russian_layout_neighbors(self):
        assert key_distance("й", "ц", "ru") == pytest.approx(1.0)
        assert key_distance("о", "л", "ru") == pytest.approx(1.0)

    def test_unknown_character_returns_far_distance(self):
        assert key_distance("a", "~", "en") == 3.0
        assert key_distance("а", "a", "ru") == 3.0


class TestIsAdjacent:
    def test_adjacent_horizontal(self):
        assert is_adjacent("a", "s", "en") is True
        assert is_adjacent("о", "л", "ru") is True

    def test_adjacent_diagonal(self):
        assert is_adjacent("a", "w", "en") is True
        assert is_adjacent("ё", "й", "ru") is True

    def test_same_key_is_not_adjacent(self):
        assert is_adjacent("a", "a", "en") is False

    def test_far_keys(self):
        assert is_adjacent("q", "p", "en") is False
        assert is_adjacent("a", "~", "en") is False


class TestSwitchLayout:
    @pytest.mark.parametrize(
        ("source", "expected"),
        [
            ("[jhjij", "хорошо"),
            ("Ghbdtn", "Привет"),
            ("ghbdtn", "привет"),
            (".,rf", "юбка"),
        ],
    )
    def test_en_to_ru(self, source, expected):
        assert switch_layout(source, "ru") == expected

    @pytest.mark.parametrize(
        ("source", "expected"),
        [
            ("привет", "ghbdtn"),
            ("Привет", "Ghbdtn"),
            ("хорошо", "[jhjij"),
            ("юбка", ".,rf"),
            ("ХОРОШО", "{JHJIJ"),
        ],
    )
    def test_ru_to_en(self, source, expected):
        assert switch_layout(source, "en") == expected

    def test_shift_symbols_en_to_ru(self):
        assert switch_layout('~{}:"<>', "ru") == "ЁХЪЖЭБЮ"

    def test_shift_symbols_ru_to_en(self):
        assert switch_layout("ЁХЪЖЭБЮ", "en") == '~{}:"<>'

    def test_unknown_characters_are_preserved(self):
        assert switch_layout("abc123 !?", "ru") == "фис123 !?"
        assert switch_layout("123", "en") == "123"


class TestDetectScript:
    @pytest.mark.parametrize(
        ("word", "expected"),
        [
            ("привет", "ru"),
            ("Привет", "ru"),
            ("ёлка", "ru"),
            ("hello", "en"),
            ("Hello123", "en"),
            ("привet", "mixed"),
            ("12345", "other"),
            ("~!@", "other"),
            ("", "other"),
        ],
    )
    def test_detect_script(self, word, expected):
        assert detect_script(word) == expected


class TestPreserveCase:
    @pytest.mark.parametrize(
        ("source", "target", "expected"),
        [
            ("GHBDTN", "привет", "ПРИВЕТ"),
            ("Ghbdtn", "привет", "Привет"),
            ("ghbdtn", "ПРИВЕТ", "привет"),
            ("ghbdtn", "Привет", "привет"),
            ("A", "b", "B"),
            ("API", "api", "API"),
            ("МЭИ", "мэи", "МЭИ"),
            ("", "привет", "привет"),
            ("привет", "", ""),
            ("Првиет", "привет", "Привет"),
        ],
    )
    def test_preserve_case(self, source, target, expected):
        assert preserve_case(source, target) == expected
