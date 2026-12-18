import pytest

from smart_keys.config import AppConfig, load_config, save_config
from smart_keys.corrector import SmartCorrector, SymSpellIndex
from smart_keys.engine import TypingEngine


def make_index(lang: str, words: dict[str, int]) -> SymSpellIndex:
    idx = SymSpellIndex(lang, max_dist=2)
    for word, freq in words.items():
        idx.add_word(word, freq)
    return idx


def build_engine(config: AppConfig | None = None, on_config_change=None) -> TypingEngine:
    ru = make_index(
        "ru",
        {
            "привет": 1000,
            "сегодня": 500,
            "хорошо": 800,
            "мир": 300,
            "ёжик": 200,
            "юбка": 100,
        },
    )
    en = make_index("en", {"hello": 1000, "world": 300, "test": 200})
    corrector = SmartCorrector(ru, en)
    return TypingEngine(corrector, config or AppConfig(), on_config_change=on_config_change)


def type_text(engine: TypingEngine, text: str, process_name: str | None = None):
    return [engine.on_char(ch, process_name) for ch in text]


class TestTypingCycle:
    def test_typo_fixed_on_space(self):
        engine = build_engine()
        actions = type_text(engine, "првиет ")

        assert all(a.kind == "none" for a in actions[:-1])
        result = actions[-1]
        assert result.kind == "replace"
        assert result.backspaces == len("првиет")
        assert result.insert_text == "привет "
        assert result.original == "првиет"
        assert result.corrected == "привет"
        assert result.reason == "typo"
        assert engine.stats.typos_fixed == 1
        assert engine.stats.layouts_fixed == 0

    def test_correct_word_produces_no_actions(self):
        engine = build_engine()
        actions = type_text(engine, "привет hello ")
        assert all(a.kind == "none" for a in actions)
        assert engine.stats.typos_fixed == 0
        assert engine.stats.layouts_fixed == 0

    @pytest.mark.parametrize("trigger", [" ", "\t", "\n", "!", "?", ")", "}"])
    def test_fix_on_various_delimiters(self, trigger):
        engine = build_engine()
        actions = type_text(engine, "првиет" + trigger)
        result = actions[-1]
        assert result.kind == "replace"
        assert result.insert_text == "привет" + trigger
        assert result.backspaces == len("првиет")
        assert result.reason == "typo"

    def test_multiple_fixes_in_one_stream(self):
        engine = build_engine()
        actions = type_text(engine, "првиет сеглдня ")
        replaces = [a for a in actions if a.kind == "replace"]
        assert [a.insert_text for a in replaces] == ["привет ", "сегодня "]
        assert engine.stats.typos_fixed == 2

    def test_layout_switch_with_symbols(self):
        engine = build_engine()
        actions = type_text(engine, "[jhjij ")
        result = actions[-1]
        assert result.kind == "replace"
        assert result.original == "[jhjij"
        assert result.corrected == "хорошо"
        assert result.insert_text == "хорошо "
        assert result.backspaces == len("[jhjij")
        assert result.reason == "layout"
        assert engine.stats.layouts_fixed == 1
        assert engine.stats.typos_fixed == 0

    def test_layout_switch_preserves_title_case(self):
        engine = build_engine()
        actions = type_text(engine, "Ghbdtn ")
        result = actions[-1]
        assert result.kind == "replace"
        assert result.insert_text == "Привет "
        assert result.reason == "layout"

    def test_layout_switch_of_word_starting_with_comma_or_dot(self):
        engine = build_engine()
        actions = type_text(engine, ".,rf ")
        result = actions[-1]
        assert result.kind == "replace"
        assert result.insert_text == "юбка "
        assert result.reason == "layout"


class TestRevert:
    def test_single_backspace_reverts_last_fix(self):
        engine = build_engine()
        type_text(engine, "првиет ")
        action = engine.on_backspace()

        assert action.kind == "replace"
        assert action.reason == "revert"
        assert action.backspaces == len("привет") + 1
        assert action.insert_text == "првиет "
        assert action.original == "привет"
        assert action.corrected == "првиет"
        assert engine.stats.reverts == 1
        assert engine.config.revert_counts["првиет"] == 1
        assert engine.config.user_words == []

    def test_second_backspace_does_nothing_after_revert(self):
        engine = build_engine()
        type_text(engine, "првиет ")
        engine.on_backspace()
        action = engine.on_backspace()
        assert action.kind == "none"
        assert engine.stats.reverts == 1

    def test_typing_new_char_cancels_revert_window(self):
        engine = build_engine()
        type_text(engine, "првиет ")
        engine.on_char("x")
        action = engine.on_backspace()
        assert action.kind == "none"
        assert engine.stats.reverts == 0
        assert engine.config.revert_counts == {}

    def test_backspace_removes_char_from_word_buffer(self):
        engine = build_engine()
        type_text(engine, "првиет")
        assert engine.on_backspace().kind == "none"
        actions = type_text(engine, "т ")
        result = actions[-1]
        assert result.kind == "replace"
        assert result.insert_text == "привет "
        assert engine.stats.reverts == 0

    def test_auto_whitelist_after_configured_reverts(self):
        config = AppConfig(auto_whitelist_after=2)
        saved: list[AppConfig] = []
        engine = build_engine(config, on_config_change=saved.append)

        type_text(engine, "првиет ")
        engine.on_backspace()
        assert config.revert_counts["првиет"] == 1
        assert "првиет" not in config.user_words
        assert engine.stats.auto_whitelisted == 0
        assert len(saved) == 1

        type_text(engine, "првиет ")
        engine.on_backspace()
        assert config.revert_counts["првиет"] == 2
        assert "првиет" in config.user_words
        assert engine.stats.auto_whitelisted == 1
        assert len(saved) == 2

        # Слово в белом списке больше не исправляется
        actions = type_text(engine, "првиет ")
        assert all(a.kind == "none" for a in actions)
        assert engine.stats.auto_whitelisted == 1
        assert len(saved) == 2

    def test_on_config_change_saves_config_to_disk(self, tmp_path):
        path = tmp_path / "config.json"
        config = AppConfig(auto_whitelist_after=1)
        engine = build_engine(config, on_config_change=lambda c: save_config(c, path))

        type_text(engine, "првиет ")
        engine.on_backspace()

        loaded = load_config(path)
        assert loaded.revert_counts.get("првиет") == 1
        assert "првиет" in loaded.user_words
        assert loaded.auto_whitelist_after == 1


class TestDisabledAndExcluded:
    def test_disabled_engine_ignores_input(self):
        config = AppConfig(enabled=False)
        engine = build_engine(config)
        actions = type_text(engine, "првиет ")
        assert all(a.kind == "none" for a in actions)
        assert engine.on_backspace().kind == "none"
        assert engine.stats.typos_fixed == 0
        assert engine.stats.layouts_fixed == 0

    @pytest.mark.parametrize("process", ["cmd.exe", "code.exe", "CMD.EXE", "PowerShell.exe"])
    def test_excluded_processes_are_ignored(self, process):
        engine = build_engine()
        actions = type_text(engine, "првиет ", process)
        assert all(a.kind == "none" for a in actions)
        assert engine.on_backspace(process).kind == "none"
        assert engine.stats.typos_fixed == 0

    def test_non_excluded_process_is_processed(self):
        engine = build_engine()
        actions = type_text(engine, "првиет ", "notepad.exe")
        assert actions[-1].kind == "replace"
        assert engine.stats.typos_fixed == 1


class TestSecretGuard:
    SECRET = "sk-" + "1234567890abcdefghijklmnopqrstuvwx"

    def test_secret_warns_once_per_line(self):
        engine = build_engine()
        actions = type_text(engine, self.SECRET)
        warns = [a for a in actions if a.kind == "warn_secret"]
        assert len(warns) == 1
        assert warns[0].reason == "OpenAI / DeepSeek API key"
        assert engine.stats.secrets_warned == 1

        more = type_text(engine, "abcdef")
        assert all(a.kind != "warn_secret" for a in more)
        assert engine.stats.secrets_warned == 1

    def test_newline_resets_secret_warning_state(self):
        engine = build_engine()
        type_text(engine, self.SECRET)
        assert engine.stats.secrets_warned == 1

        engine.on_char("\n")
        actions = type_text(engine, self.SECRET)
        warns = [a for a in actions if a.kind == "warn_secret"]
        assert len(warns) == 1
        assert engine.stats.secrets_warned == 2

    def test_secret_guard_can_be_disabled(self):
        config = AppConfig(secret_guard=False)
        engine = build_engine(config)
        actions = type_text(engine, self.SECRET)
        assert all(a.kind != "warn_secret" for a in actions)
        assert engine.stats.secrets_warned == 0


class TestNavigation:
    def test_navigation_discards_pending_word(self):
        engine = build_engine()
        type_text(engine, "првиет")
        engine.on_navigation()
        actions = type_text(engine, " ")
        assert all(a.kind == "none" for a in actions)
        assert engine.stats.typos_fixed == 0

    def test_navigation_disables_instant_revert(self):
        engine = build_engine()
        type_text(engine, "првиет ")
        engine.on_navigation()
        action = engine.on_backspace()
        assert action.kind == "none"
        assert engine.stats.reverts == 0
        assert engine.config.revert_counts == {}
