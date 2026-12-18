//! Быстрый детектор случайного ввода секретов (без зависимости regex).

pub fn luhn_check(digits: &str) -> bool {
    let len = digits.len();
    if !(13..=19).contains(&len) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, b) in digits.bytes().rev().enumerate() {
        let mut d = (b - b'0') as u32;
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_word_boundary(bytes: &[u8], idx: usize) -> bool {
    idx == 0 || !is_token_char(bytes[idx - 1])
}

fn has_prefixed_token(s: &str, prefix: &str, min_tail: usize, allow_dash: bool) -> bool {
    let bytes = s.as_bytes();
    let mut start = 0;
    while let Some(pos) = s[start..].find(prefix) {
        let abs = start + pos;
        if is_word_boundary(bytes, abs) {
            let tail_start = abs + prefix.len();
            let mut tail_len = 0;
            for &b in &bytes[tail_start..] {
                let ok = b.is_ascii_alphanumeric() || b == b'_' || (allow_dash && b == b'-');
                if ok {
                    tail_len += 1;
                } else {
                    break;
                }
            }
            if tail_len >= min_tail {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}

/// Обобщённый `sk-`, но НЕ `sk-ant-` (у Anthropic свой тип и свой порог хвоста).
fn has_generic_sk(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut start = 0;
    while let Some(pos) = s[start..].find("sk-") {
        let abs = start + pos;
        if is_word_boundary(bytes, abs) && !s[abs..].starts_with("sk-ant-") {
            let mut tail_len = 0;
            for &b in &bytes[abs + 3..] {
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                    tail_len += 1;
                } else {
                    break;
                }
            }
            if tail_len >= 20 {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}

fn has_telegram_token(s: &str) -> bool {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' && i >= 8 {
            let mut d = 0;
            let mut k = i;
            while k > 0 && bytes[k - 1].is_ascii_digit() {
                d += 1;
                k -= 1;
            }
            if (8..=11).contains(&d) && is_word_boundary(bytes, k) {
                let mut t = 0;
                for &tb in &bytes[i + 1..] {
                    if is_token_char(tb) {
                        t += 1;
                    } else {
                        break;
                    }
                }
                if (30..=45).contains(&t) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_bank_card(s: &str) -> bool {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let mut digits = String::with_capacity(20);
            let mut j = i;
            while j < n {
                let b = bytes[j];
                if b.is_ascii_digit() {
                    digits.push(b as char);
                    if digits.len() > 19 {
                        break;
                    }
                } else if b == b' ' || b == b'-' {
                    // допускаем одиночный разделитель
                    if j + 1 < n && (bytes[j + 1] == b' ' || bytes[j + 1] == b'-') {
                        break;
                    }
                } else {
                    break;
                }
                j += 1;
            }
            if (digits.len() == 15 || digits.len() == 16) && luhn_check(&digits) {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// Возвращает все типы найденных в тексте секретов (в порядке приоритета).
pub fn detect_secrets(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    if text.len() < 13 {
        return found;
    }
    if text.contains("-----BEGIN PRIVATE KEY-----")
        || text.contains("-----BEGIN RSA PRIVATE KEY-----")
        || text.contains("-----BEGIN EC PRIVATE KEY-----")
        || text.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
    {
        found.push("Private Key header");
    }
    // Anthropic проверяем строго до OpenAI/DeepSeek!
    if has_prefixed_token(text, "sk-ant-", 20, true) {
        found.push("Anthropic API key");
    }
    if has_prefixed_token(text, "sk-proj-", 20, true)
        || has_prefixed_token(text, "sk-live-", 20, true)
        || has_prefixed_token(text, "sk-test-", 20, true)
        || has_generic_sk(text)
    {
        found.push("OpenAI / DeepSeek API key");
    }
    if has_prefixed_token(text, "AIza", 30, true) {
        found.push("Google API key");
    }
    if has_prefixed_token(text, "github_pat_", 30, false)
        || has_prefixed_token(text, "ghp_", 25, false)
        || has_prefixed_token(text, "gho_", 25, false)
        || has_prefixed_token(text, "ghu_", 25, false)
        || has_prefixed_token(text, "ghs_", 25, false)
        || has_prefixed_token(text, "ghr_", 25, false)
    {
        found.push("GitHub token");
    }
    if has_prefixed_token(text, "AKIA", 16, false) || has_prefixed_token(text, "ASIA", 16, false) {
        found.push("AWS Access Key");
    }
    if has_telegram_token(text) {
        found.push("Telegram Bot token");
    }
    if has_bank_card(text) {
        found.push("Bank card number");
    }
    found
}

/// Возвращает тип найденного секрета или None.
pub fn detect_secret(text: &str) -> Option<&'static str> {
    detect_secrets(text).into_iter().next()
}
