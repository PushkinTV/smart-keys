import json

import pytest

from smart_keys.config import AppConfig, load_config, save_config


class TestConfigIO:
    def test_load_missing_creates_default_file(self, tmp_path):
        path = tmp_path / "config.json"
        assert not path.exists()
        cfg = load_config(path)
        assert cfg == AppConfig()
        assert path.exists()
        raw = json.loads(path.read_text(encoding="utf-8"))
        assert raw["enabled"] is True
        assert raw["autocorrect"] is True

    def test_save_and_load_roundtrip(self, tmp_path):
        path = tmp_path / "config.json"
        original = AppConfig(
            enabled=False,
            autocorrect=False,
            layout_switch=False,
            secret_guard=False,
            auto_whitelist_after=5,
            min_word_len=4,
            excluded_processes=["cmd.exe", "code.exe"],
            user_words=["Москва", "API"],
            revert_counts={"слво": 2},
        )
        save_config(original, path)
        loaded = load_config(path)
        assert loaded == original

    def test_save_creates_parent_directories(self, tmp_path):
        path = tmp_path / "nested" / "dir" / "config.json"
        save_config(AppConfig(), path)
        assert path.exists()
        assert not path.with_suffix(".tmp").exists()

    def test_unknown_fields_are_ignored(self, tmp_path):
        path = tmp_path / "config.json"
        data = {
            "enabled": False,
            "autocorrect": False,
            "unknown_field": 42,
            "another": {"nested": True},
        }
        path.write_text(json.dumps(data), encoding="utf-8")
        cfg = load_config(path)
        assert cfg.enabled is False
        assert cfg.autocorrect is False
        assert cfg.layout_switch is True
        assert not hasattr(cfg, "unknown_field")

    def test_partial_json_uses_defaults_for_missing_fields(self, tmp_path):
        path = tmp_path / "config.json"
        path.write_text(json.dumps({"min_word_len": 5}), encoding="utf-8")
        cfg = load_config(path)
        assert cfg.min_word_len == 5
        assert cfg.enabled is True
        assert cfg.secret_guard is True
        assert cfg.auto_whitelist_after == 2

    @pytest.mark.parametrize(
        "broken",
        [
            "{not valid json",
            "",
            "[1, 2, 3]",
            "null",
            '"just a string"',
        ],
    )
    def test_broken_json_returns_default_config(self, tmp_path, broken):
        path = tmp_path / "config.json"
        path.write_text(broken, encoding="utf-8")
        cfg = load_config(path)
        assert cfg == AppConfig()

    def test_broken_json_does_not_overwrite_file(self, tmp_path):
        path = tmp_path / "config.json"
        path.write_text("{broken", encoding="utf-8")
        load_config(path)
        assert path.read_text(encoding="utf-8") == "{broken"


class TestAppConfig:
    def test_default_excluded_processes_include_terminals_and_ides(self):
        cfg = AppConfig()
        excluded = cfg.normalized_excluded()
        for process in ("cmd.exe", "powershell.exe", "code.exe", "keepass.exe"):
            assert process in excluded

    def test_normalized_excluded_lowercases_strips_and_filters_empty(self):
        cfg = AppConfig(excluded_processes=[" CMD.EXE ", "", "   ", "Code.exe"])
        assert cfg.normalized_excluded() == {"cmd.exe", "code.exe"}

    def test_normalized_user_words_lowercases_strips_and_filters_empty(self):
        cfg = AppConfig(user_words=[" Москва ", "", "  ", "API"])
        assert cfg.normalized_user_words() == {"москва", "api"}

    def test_record_revert_counts_and_whitelists(self):
        cfg = AppConfig(auto_whitelist_after=3)
        assert cfg.record_revert("Слво") is False
        assert cfg.revert_counts == {"слво": 1}
        assert cfg.record_revert("слво") is False
        assert cfg.revert_counts == {"слво": 2}
        assert cfg.record_revert("СЛВО") is True
        assert cfg.revert_counts == {"слво": 3}
        assert cfg.user_words == ["слво"]
        # Повторный откат уже белого слова не увеличивает счётчик
        assert cfg.record_revert("слво") is False
        assert cfg.revert_counts["слво"] == 3

    def test_record_revert_with_threshold_one(self):
        cfg = AppConfig(auto_whitelist_after=1)
        assert cfg.record_revert("Слово") is True
        assert cfg.user_words == ["слово"]

    def test_record_revert_ignores_empty_words(self):
        cfg = AppConfig()
        assert cfg.record_revert("") is False
        assert cfg.record_revert("   ") is False
        assert cfg.revert_counts == {}
        assert cfg.user_words == []
