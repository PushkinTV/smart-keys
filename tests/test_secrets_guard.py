import pytest

from smart_keys.secrets_guard import detect_secret, luhn_check


class TestLuhnCheck:
    @pytest.mark.parametrize(
        "digits",
        [
            "4111111111111111",
            "5555555555554444",
            "378282246310005",
        ],
    )
    def test_valid_numbers(self, digits):
        assert luhn_check(digits) is True

    @pytest.mark.parametrize(
        "digits",
        [
            "4111111111111112",
            "1234567812345678",
            "4111 1111 1111 1111",
            "4111-1111-1111-1111",
            "411111111111",
            "1" * 20,
            "",
            "abcd",
        ],
    )
    def test_invalid_numbers(self, digits):
        assert luhn_check(digits) is False


class TestDetectSecretPatterns:
    @pytest.mark.parametrize(
        "text",
        [
            "sk-" + "1234567890abcdefghijklmnopqrstuvwx",
            "sk-proj-" + "1234567890abcdefghijklmnopqrstuv",
            "sk-live-" + "1234567890abcdefghijklmnopqrstuv",
            "sk-test-" + "1234567890abcdefghijklmnopqrstuv",
        ],
    )
    def test_openai_deepseek_keys(self, text):
        assert detect_secret(text) == "OpenAI / DeepSeek API key"

    def test_anthropic_key(self):
        text = "sk-ant-api03-" + "abcdefghijklmnopqrstuvwxyz012345"
        assert detect_secret(text) == "Anthropic API key"

    def test_google_api_key(self):
        text = "AIza" + "A" * 35
        assert detect_secret(text) == "Google API key"

    @pytest.mark.parametrize("prefix", ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"])
    def test_github_classic_tokens(self, prefix):
        text = prefix + "aB3" * 12
        assert detect_secret(text) == "GitHub token"

    def test_github_fine_grained_pat(self):
        text = "github_pat_" + "aB3_" * 10
        assert detect_secret(text) == "GitHub token"

    def test_telegram_bot_token(self):
        text = "123456789:AA" + "aB3_-" * 7
        assert detect_secret(text) == "Telegram Bot token"

    def test_aws_access_key(self):
        text = "AKIA" + "A1B2C3D4E5F6G7H8"
        assert detect_secret(text) == "AWS Access Key"

    @pytest.mark.parametrize(
        "text",
        [
            "-----BEGIN PRIVATE KEY-----",
            "-----BEGIN RSA PRIVATE KEY-----",
            "-----BEGIN EC PRIVATE KEY-----",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        ],
    )
    def test_private_key_header(self, text):
        assert detect_secret(text) == "Private Key header"

    @pytest.mark.parametrize(
        "text",
        [
            "4111111111111111",
            "4111 1111 1111 1111",
            "4111-1111-1111-1111",
            "Оплата: 4111 1111 1111 1111.",
        ],
    )
    def test_valid_bank_cards(self, text):
        assert detect_secret(text) == "Bank card number"

    def test_valid_15_digit_card(self):
        assert detect_secret("3782 8224 6310 005") == "Bank card number"


class TestDetectSecretNegatives:
    @pytest.mark.parametrize(
        "text",
        [
            "",
            "1234",
            "sk-abc",
            "hello world ordinary text",
            "просто обычный русский текст без секретов",
            "version 1.2.3 build 456789",
        ],
    )
    def test_plain_text_and_short_strings(self, text):
        assert detect_secret(text) is None

    @pytest.mark.parametrize(
        "text",
        [
            "4111 1111 1111 1112",
            "4111-1111-1111-1112",
            "1234 5678 9012 3456",
        ],
    )
    def test_cards_with_invalid_luhn(self, text):
        assert detect_secret(text) is None

    def test_short_card_like_number(self):
        assert detect_secret("4111111111111") is None

    def test_partial_api_key_prefix(self):
        assert detect_secret("sk-1234567890") is None
        assert detect_secret("ghp_short") is None
