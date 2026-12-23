use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Ru,
    En,
    Mixed,
    Other,
}

/// Ряды клавиш и сдвиг каждого ряда вправо в ширинах клавиши (обычная раскладка ANSI:
/// Tab занимает 1,5 клавиши, Caps Lock 1,75, левый Shift 2,25).
const EN_ROWS: &[(&str, f32)] = &[
    ("`1234567890-=", 0.0),
    ("qwertyuiop[]\\", 1.5),
    ("asdfghjkl;'", 1.75),
    ("zxcvbnm,./", 2.25),
];

const RU_ROWS: &[(&str, f32)] = &[
    ("ё1234567890-=", 0.0),
    ("йцукенгшщзхъ\\", 1.5),
    ("фывапролджэ", 1.75),
    ("ячсмитьбю.", 2.25),
];

/// Клавиши левой руки при десятипальцевом наборе.
const LEFT_EN: &str = "`12345qwertasdfgzxcvb";
const LEFT_RU: &str = "ё12345йцукефывапячсми";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hand {
    Left,
    Right,
    Unknown,
}

pub fn hand(ch: char, lang: Lang) -> Hand {
    let low = ch.to_lowercase().next().unwrap_or(ch);
    let left = match lang {
        Lang::Ru => LEFT_RU,
        Lang::En => LEFT_EN,
    };
    if left.contains(low) {
        Hand::Left
    } else if key_coords(low, lang).is_some() {
        Hand::Right
    } else {
        Hand::Unknown
    }
}

const EN_TO_RU_PAIRS: &[(char, char)] = &[
    ('`', 'ё'), ('~', 'Ё'),
    ('q', 'й'), ('w', 'ц'), ('e', 'у'), ('r', 'к'), ('t', 'е'), ('y', 'н'), ('u', 'г'), ('i', 'ш'), ('o', 'щ'), ('p', 'з'), ('[', 'х'), (']', 'ъ'),
    ('Q', 'Й'), ('W', 'Ц'), ('E', 'У'), ('R', 'К'), ('T', 'Е'), ('Y', 'Н'), ('U', 'Г'), ('I', 'Ш'), ('O', 'Щ'), ('P', 'З'), ('{', 'Х'), ('}', 'Ъ'),
    ('a', 'ф'), ('s', 'ы'), ('d', 'в'), ('f', 'а'), ('g', 'п'), ('h', 'р'), ('j', 'о'), ('k', 'л'), ('l', 'д'), (';', 'ж'), ('\'', 'э'),
    ('A', 'Ф'), ('S', 'Ы'), ('D', 'В'), ('F', 'А'), ('G', 'П'), ('H', 'Р'), ('J', 'О'), ('K', 'Л'), ('L', 'Д'), (':', 'Ж'), ('"', 'Э'),
    ('z', 'я'), ('x', 'ч'), ('c', 'с'), ('v', 'м'), ('b', 'и'), ('n', 'т'), ('m', 'ь'), (',', 'б'), ('.', 'ю'),
    ('Z', 'Я'), ('X', 'Ч'), ('C', 'С'), ('V', 'М'), ('B', 'И'), ('N', 'Т'), ('M', 'Ь'), ('<', 'Б'), ('>', 'Ю'),
];

/// «Русская» от Apple, которую macOS включает сама: «ё» и знаки у неё на других клавишах.
/// А «Русская – ПК» — такая же, как в Windows.
static APPLE_RUSSIAN: AtomicBool = AtomicBool::new(false);

const APPLE_PAIRS: &[(char, char)] = &[('\\', 'ё'), ('|', 'Ё'), ('`', ']'), ('~', '[')];

pub fn set_apple_russian(on: bool) {
    APPLE_RUSSIAN.store(on, Ordering::Relaxed);
}

pub fn key_coords(ch: char, lang: Lang) -> Option<(f32, f32)> {
    let low = ch.to_lowercase().next()?;
    let rows = match lang {
        Lang::Ru => RU_ROWS,
        Lang::En => EN_ROWS,
    };
    for (y, (row, offset)) in rows.iter().enumerate() {
        for (x, rc) in row.chars().enumerate() {
            if rc == low {
                return Some((x as f32 + offset, y as f32));
            }
        }
    }
    None
}

pub fn key_distance(a: char, b: char, lang: Lang) -> f32 {
    let la = a.to_lowercase().next().unwrap_or(a);
    let lb = b.to_lowercase().next().unwrap_or(b);
    if la == lb {
        return 0.0;
    }
    match (key_coords(la, lang), key_coords(lb, lang)) {
        (Some((x1, y1)), Some((x2, y2))) => (x1 - x2).hypot(y1 - y2),
        _ => 3.0,
    }
}

pub fn is_adjacent(a: char, b: char, lang: Lang) -> bool {
    let d = key_distance(a, b, lang);
    d > 0.0 && d <= 1.35
}

pub fn switch_layout(text: &str, to_lang: Lang) -> String {
    switch_between(text, to_lang, APPLE_RUSSIAN.load(Ordering::Relaxed))
}

fn switch_between(text: &str, to_lang: Lang, apple: bool) -> String {
    let own: &[(char, char)] = if apple { APPLE_PAIRS } else { &[] };
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        let mut pairs = own.iter().chain(EN_TO_RU_PAIRS);
        let mapped = match to_lang {
            Lang::Ru => pairs.find(|(e, _)| *e == ch).map(|(_, r)| *r),
            Lang::En => pairs.find(|(_, r)| *r == ch).map(|(e, _)| *e),
        };
        out.push(mapped.unwrap_or(ch));
    }
    out
}

/// Знак препинания, набранный в чужой раскладке, → знак, который хотели:
/// запятая в русской раскладке — это «?» в английской, точка — «/».
pub fn switch_punct(ch: char, to_lang: Lang) -> char {
    switch_sign(ch, to_lang, APPLE_RUSSIAN.load(Ordering::Relaxed))
}

fn switch_sign(ch: char, to_lang: Lang, apple: bool) -> char {
    match (to_lang, ch) {
        (Lang::Ru, '^') if apple => ',',
        (Lang::Ru, '&') if apple => '.',
        (Lang::Ru, '$') if apple => '%',
        (Lang::Ru, '@') if apple => '"',
        // «/» и «?» у неё там же, где в английской раскладке.
        _ if apple => ch,
        (Lang::Ru, '?') => ',',
        (Lang::Ru, '/') => '.',
        (Lang::Ru, '&') => '?',
        (Lang::Ru, '^') => ':',
        (Lang::Ru, '$') => ';',
        (Lang::Ru, '@') => '"',
        (Lang::En, ',') => '?',
        (Lang::En, '?') => '&',
        _ => ch,
    }
}

pub fn is_ru_letter(ch: char) -> bool {
    matches!(ch, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

pub fn is_en_letter(ch: char) -> bool {
    ch.is_ascii_alphabetic()
}

pub fn detect_script(word: &str) -> Script {
    let mut has_ru = false;
    let mut has_en = false;
    for ch in word.chars() {
        if is_ru_letter(ch) {
            has_ru = true;
        } else if is_en_letter(ch) {
            has_en = true;
        }
    }
    match (has_ru, has_en) {
        (true, false) => Script::Ru,
        (false, true) => Script::En,
        (true, true) => Script::Mixed,
        (false, false) => Script::Other,
    }
}

pub fn is_extra_layout_char(ch: char) -> bool {
    matches!(
        ch,
        '[' | ']' | ';' | '\'' | ',' | '.' | '`' | '~' | '{' | '}' | ':' | '"' | '<' | '>'
    )
}

pub fn preserve_case(source: &str, target: &str) -> String {
    let src_chars: Vec<char> = source.chars().collect();
    if src_chars.is_empty() || target.is_empty() {
        return target.to_string();
    }
    let all_upper = src_chars.len() > 1
        && src_chars.iter().any(|c| c.is_alphabetic())
        && src_chars.iter().all(|c| !c.is_alphabetic() || c.is_uppercase());
    if all_upper {
        return target.to_uppercase();
    }
    let first_upper = src_chars[0].is_uppercase()
        || matches!(src_chars[0], '~' | '{' | '}' | ':' | '"' | '<' | '>')
        || src_chars
            .iter()
            .find(|c| c.is_alphabetic())
            .map_or(false, |c| c.is_uppercase());
    if first_upper {
        let mut t_chars = target.chars();
        if let Some(first) = t_chars.next() {
            let mut res = first.to_uppercase().to_string();
            res.push_str(&t_chars.as_str().to_lowercase());
            return res;
        }
    }
    target.to_lowercase()
}
