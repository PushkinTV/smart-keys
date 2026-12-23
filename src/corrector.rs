//! Решение: оставить набранное как есть или заменить — и на что.
//!
//! Все объяснения набранного соревнуются на одной шкале вероятностей:
//!
//! * человек набрал ровно то, что хотел (слово из словаря или незнакомое);
//! * это опечатка в слове словаря;
//! * это слово набрано в чужой раскладке (возможно, тоже с опечаткой);
//! * внутрь слова попал случайный пробел.
//!
//! Замена делается, только если одно объяснение вероятнее всех остальных ВМЕСТЕ взятых
//! в e^threshold раз. Испорченное верное слово раздражает сильнее, чем пропущенная
//! опечатка, поэтому порог больше нуля, а когда замену нельзя отменить (Enter
//! отправляет сообщение) или слева может быть обрывок слова — порог ещё выше.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::keyboard_geo::{
    is_en_letter, is_ru_letter, preserve_case, switch_layout, switch_punct, Lang,
};
use crate::lexicon::Lexicon;
use crate::model::{decode, either, encode, Params, EN_LETTERS, MAX_WORD, RU_LETTERS};

/// Приставки, которые по-английски пишут через дефис: «non-ASCII», «re-parse».
const EN_PREFIXES: &[&str] = &[
    "non", "sub", "re", "pre", "de", "un", "co", "anti", "auto", "multi", "counter", "inter",
    "over", "under", "semi", "meta", "micro", "mini", "mid", "ex", "self", "cross", "hyper",
    "super", "ultra", "pseudo", "post", "pro", "bi", "tri",
];

/// Короткая латиница, которую в русском тексте пишут нарочно.
const EN_SHORT_KEEP: &[&str] = &[
    "ok", "ai", "it", "id", "js", "ts", "py", "rs", "go", "no", "to", "in", "is", "on", "at", "of",
    "or", "by", "as", "we", "he", "me", "my", "up", "do", "so", "if", "be", "an", "us", "tv", "pc",
    "os", "ui", "ux", "db", "ip", "vk", "tg", "pr", "ci", "cd", "ml", "dl", "cv", "am", "vs", "gb",
    "mb", "kb", "hr", "qa", "pm", "cs", "ds", "fn", "ls", "rm", "mv", "cp", "ps", "sh", "gh", "ig", "ns", "ms", "px", "kg", "km",
    "cm", "mm", "dj", "uv", "jq",
];

/// Русские слова в одну-две буквы, на которые есть смысл переключать раскладку.
const RU_SHORT: &[&str] = &[
    "у", "в", "и", "с", "о", "я", "к", "а", "не", "на", "по", "за", "из", "от", "до", "то", "да",
    "но", "ты", "мы", "вы", "он", "ее", "их", "им", "бы", "ли", "же", "ну", "ни", "со", "ко", "во",
    "об", "уж", "эй", "ах", "ох", "ей", "ок",
];

/// Окончания, с которыми личное слово из белого списка тоже не трогаем: рилс → рилсы.
const RU_ENDINGS: &[&str] = &[
    "", "а", "я", "о", "е", "ы", "и", "у", "ю", "й", "ь", "ом", "ем", "ой", "ей", "ою", "ею", "ам",
    "ям", "ах", "ях", "ов", "ев", "ами", "ями", "ик", "ики", "ок",
];

/// Первые части сложных слов: «видеомониторинг», «четырёхъядерный». Только такие, что
/// не спутать с предлогом, у которого пропустили пробел.
const COMBINING: &[&str] = &[
    "авиа", "авто", "агро", "аква", "анти", "аудио", "аэро", "бензо", "вело", "видео", "вибро",
    "восьми", "высоко", "газо", "гидро", "гипер", "дву", "двух", "девяти", "десяти", "евро", "интер",
    "инфо", "кардио", "квази", "кибер", "кино", "контр", "кофе", "космо", "крипто", "лесо", "макро", "мало",
    "мега", "медиа", "мета", "метео", "микро", "мини", "много", "моно", "мото", "мульти", "нано",
    "нарко", "нейро", "нефте", "низко", "ново", "обще", "одно", "паро", "пиро", "плазмо", "поли",
    "полу", "психо", "пяти", "радио", "ретро", "само", "сверх", "свеже", "семи", "спец", "средне",
    "стерео", "супер", "теле", "тепло", "термо", "техно", "трех", "турбо", "ультра", "фито", "фото",
    "четырех", "шести", "экзо", "экстра", "электро", "энерго", "этно",
];

/// Приставки, с которыми свободно образуются новые глаголы: «задокументировать»,
/// «переиспользовать», «воспрепятствовать».
const VERB_PREFIXES: &[&str] = &[
    "воз", "вос", "вы", "до", "за", "из", "ис", "на", "недо", "о", "об", "от", "пере", "по", "под",
    "пред", "при", "про", "раз", "рас", "ре", "де", "с", "у",
];
/// По окончанию отличаем глагол или причастие от существительного, к которому прилип
/// предлог: «поулице» — это «по улице».
const VERB_ENDINGS: &[&str] = &[
    "ть", "ет", "ют", "ут", "ит", "ят", "ат", "ем", "им", "ешь", "ишь", "ете", "ите", "ла", "ло", "ли",
    "ал", "ил", "ую", "ай", "уй", "йте", "ован", "ована", "овано", "ованы", "нный", "нная", "нное",
    "нные", "нного", "нной", "нному", "нным", "нном", "нную", "нных", "нными", "щий", "щая", "щее",
    "щие", "щего", "щей", "щему", "щим", "щем", "щую", "щих", "щими", "мый", "мая", "мое", "мые", "мого",
    "мому", "мым", "мом", "мую", "мых", "мыми", "вший", "вшая", "вшие", "вание", "вания", "ванию", "ванием",
];
/// Окончания прилагательных: с ними «не» пишется слитно («неэкспортируемыми»), а с
/// глаголами — нет («незнаю» — ошибка).
const ADJ_ENDINGS: &[&str] = &[
    "ый", "ий", "ая", "яя", "ое", "ее", "ые", "ие", "ого", "его", "ому", "ему", "ыми", "ими", "ых", "их",
    "ую", "юю",
];

/// Знаки, которые могут стоять вплотную перед словом и сразу после него.
const OPENING: &str = "([{«„“\"'*~—–-";
const CLOSING: &str = ".,:;!?)]}»”“\"'*~…—–-";

/// Цена знака вплотную к слову: запятая после слова — обычное дело, точка с запятой
/// перед ним — почти наверняка буква «ж» в чужой раскладке.
fn edge_cost(chars: &[char], leading: bool) -> f32 {
    chars
        .iter()
        .map(|c| match (leading, c) {
            (true, '(' | '"' | '«' | '„' | '“') => 3.0,
            (true, '[' | '{' | '\'' | '*' | '~' | '-' | '—' | '–') => 4.0,
            (true, _) => 7.0,
            (false, ',' | '.') => 1.8,
            (false, '!' | '?' | ')' | ':' | '»' | '…') => 3.0,
            (false, _) => 4.2,
        })
        .sum()
}

/// Частота личного слова в пересчёте на весь корпус: примерно как у «клавиатура».
const USER_WORD_PER_MILLION: f64 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionKind {
    Typo,
    Layout,
    Split,
    Join,
}

/// Что известно вокруг слова.
#[derive(Debug, Clone, Default)]
pub struct Ctx<'a> {
    /// Предыдущее слово, если между ним и этим ровно один пробел.
    pub prev: Option<&'a str>,
    pub prev_lang: Option<Lang>,
    /// Предыдущее слово, если это одна-две латинские буквы: «я yt знаю».
    pub prev_tiny_latin: Option<&'a str>,
    /// Предыдущее слово только что пришлось переводить из чужой раскладки.
    pub wrong_layout: bool,
    /// Слово открывает фразу: заглавная буква ничего не значит.
    pub sentence_start: bool,
    /// Курсор ставили мышью или стрелками: слева может быть начало этого же слова.
    pub partial: bool,
    /// Исправление нельзя будет отменить (Enter отправляет сообщение).
    pub no_undo: bool,
    /// Редактор кода или терминал: латиницу не исправлять, только русский текст.
    pub prose_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Correction {
    /// Хвост текста на экране, который надо заменить.
    pub original: String,
    pub corrected: String,
    pub kind: CorrectionKind,
    /// Язык, на который пора переключить раскладку.
    pub switch_to: Option<Lang>,
    /// Во сколько раз (e^odds) исправление вероятнее всего остального.
    pub odds: f32,
}

/// Одно объяснение набранного и его цена.
#[derive(Debug, Clone)]
pub struct Hypothesis {
    pub cost: f32,
    /// `None` — оставить как есть.
    pub fix: Option<Correction>,
}

pub struct Settings<'a> {
    pub user_words: &'a HashSet<String>,
    pub reverts: Option<&'a HashMap<String, u32>>,
    pub autocorrect: bool,
    pub layout_switch: bool,
    pub min_len: usize,
}

pub struct SmartCorrector {
    pub ru: Lexicon,
    pub en: Lexicon,
    pub params: Params,
    habits: HashMap<&'static str, String>,
    /// Личные слова, которые добавлены в словари, и частоты, что были там до этого.
    learned: Vec<(String, Option<u64>)>,
}

/// Привычные ошибки, у которых ответ один и известен заранее: «вообщем» → «в общем».
fn habits() -> HashMap<&'static str, String> {
    include_str!("../dictionaries/ru_wrong.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .flat_map(str::split_whitespace)
        .filter_map(|item| item.split_once('='))
        .map(|(wrong, right)| (wrong, right.replace('_', " ")))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Lower,
    Title,
    Upper,
    Mixed,
}

fn case_of(word: &str) -> Case {
    let mut letters = word.chars().filter(|c| c.is_alphabetic());
    let Some(first) = letters.next() else { return Case::Lower };
    let (mut up, mut low) = (0, 0);
    for c in letters {
        if c.is_uppercase() {
            up += 1;
        } else {
            low += 1;
        }
    }
    match (first.is_uppercase(), up, low) {
        (true, 0, _) => Case::Title,
        (true, _, 0) => Case::Upper,
        (false, 0, _) => Case::Lower,
        _ => Case::Mixed,
    }
}

/// Возвращает «ё» туда, где человек её набрал: словарь букву ё от е не отличает.
fn restore_yo(typed: &str, fixed: &str) -> String {
    let t: Vec<char> = typed.to_lowercase().chars().collect();
    let mut f: Vec<char> = fixed.chars().collect();
    let same = |a: char, b: char| a == b || (a == 'ё' && b == 'е');
    let mut i = 0;
    while i < t.len().min(f.len()) && same(t[i], f[i]) {
        f[i] = t[i];
        i += 1;
    }
    let mut k = 1;
    while k + i <= t.len().min(f.len()) && same(t[t.len() - k], f[f.len() - k]) {
        let at = f.len() - k;
        f[at] = t[t.len() - k];
        k += 1;
    }
    f.into_iter().collect()
}

/// «ооочень», «даааа» — тянут нарочно, это не опечатка.
fn stretched(w: &[u8]) -> bool {
    w.windows(3).any(|t| t[0] == t[1] && t[1] == t[2])
}

/// Само слово без знаков вокруг, строчными: под этим именем оно попадает в белый список.
pub fn core_of(token: &str) -> String {
    let ru = token.chars().any(is_ru_letter);
    let letter = |c: char| if ru { is_ru_letter(c) } else { is_en_letter(c) };
    token.trim_matches(|c| !letter(c)).to_lowercase()
}

fn normal(word: &str) -> String {
    word.to_lowercase().replace('ё', "е")
}

/// Слово из белого списка — само или с русским окончанием.
pub fn is_user_word(word: &str, user_words: &HashSet<String>) -> bool {
    if user_words.is_empty() {
        return false;
    }
    let w = normal(word);
    if user_words.contains(&w) || user_words.contains(&word.to_lowercase()) {
        return true;
    }
    user_words.iter().any(|u| {
        let u = normal(u);
        if u.chars().count() < 4 || !u.chars().all(is_ru_letter) {
            return false;
        }
        let stem = u.trim_end_matches(|c| "аяоеыиуюьй".contains(c));
        stem.chars().count() >= 3
            && w.strip_prefix(stem).map_or(false, |rest| RU_ENDINGS.contains(&rest))
    })
}

impl SmartCorrector {
    pub fn new(ru: Lexicon, en: Lexicon) -> Self {
        let params = ru.channel.p;
        Self { ru, en, params, habits: habits(), learned: Vec::new() }
    }

    /// Загружает готовые словари `ru.skd` и `en.skd`. Если их нет, программа работает
    /// вхолостую и ничего не исправляет — это лучше, чем исправлять наугад.
    pub fn load_default(dict_dir: &Path) -> Self {
        Self::load_with(dict_dir, Params::default())
    }

    pub fn load_with(dict_dir: &Path, params: Params) -> Self {
        let get = |lang, name: &str| {
            Lexicon::load(lang, &dict_dir.join(name), params)
                .unwrap_or_else(|_| Lexicon::new(lang, params))
        };
        let mut both = Self::new(get(Lang::Ru, "ru.skd"), get(Lang::En, "en.skd"));
        both.params = params;
        both
    }

    pub fn is_ready(&self) -> bool {
        !self.ru.is_empty()
    }

    fn lex_of(&mut self, word: &str) -> &mut Lexicon {
        if word.chars().any(is_ru_letter) { &mut self.ru } else { &mut self.en }
    }

    /// Личные слова становятся не только неприкосновенными, но и возможными ответами:
    /// «такпои» → «такопи». Прошлый список при этом забывается.
    pub fn learn_user_words<'a>(&mut self, words: impl Iterator<Item = &'a String>) {
        for (word, freq) in std::mem::take(&mut self.learned).into_iter().rev() {
            self.lex_of(&word).restore_word(&word, freq);
        }
        for word in words {
            let lex = self.lex_of(word);
            let freq = (f64::from(lex.ln_total()).exp() / 1e6 * USER_WORD_PER_MILLION).max(1.0);
            let before = lex.extra_freq(word);
            lex.add_word(word, freq as u64);
            if lex.extra_freq(word) != before {
                self.learned.push((word.clone(), before));
            }
        }
    }

    fn lex(&self, lang: Lang) -> &Lexicon {
        match lang {
            Lang::Ru => &self.ru,
            Lang::En => &self.en,
        }
    }

    fn lang_cost(&self, lang: Lang, prev: Option<Lang>) -> f32 {
        let p = &self.params;
        match (prev, lang) {
            (Some(a), b) if a == b => p.lang_same,
            (Some(Lang::Ru), Lang::En) => p.lang_switch,
            (Some(Lang::En), Lang::Ru) => p.lang_switch * 0.35,
            (_, Lang::Ru) => p.lang_same,
            (_, Lang::En) => p.lang_switch * 0.8,
        }
    }

    /// Цена того, что слово набрано в раскладке `typed`, хотя нужна была другая.
    fn layout_cost(&self, typed: Lang, ctx: &Ctx) -> f32 {
        let p = &self.params;
        match ctx.prev_lang {
            None => p.layout,
            // Прошлое слово переведено: оно тоже было набрано в `typed`.
            Some(shown) if ctx.wrong_layout && shown != typed => p.layout_again,
            Some(shown) if shown == typed => p.layout_forgot,
            Some(_) => p.layout_slip,
        }
    }

    /// Цена того, что человек набрал ровно то, что хотел.
    fn keep_cost(&self, w: &[u8], lang: Lang, case: Case, ctx: &Ctx) -> f32 {
        let p = &self.params;
        let lex = self.lex(lang);
        let known = lex.lookup(w).unwrap_or(f32::INFINITY);
        let name = if case == Case::Title && !ctx.sentence_start { p.name_bonus } else { 0.0 };
        let unknown = match lang {
            Lang::Ru => {
                // Незнакомое слово: похоже на русское или набор букв вроде «мгту».
                let random = 2.3 + w.len() as f32 * 3.5;
                let fresh = p.oov_ru + either(lex.lm().cost(w), random);
                if known.is_finite() { fresh } else { either(fresh, self.derived_cost(w)) }
            }
            Lang::En => {
                let rate = if ctx.prose_only {
                    0.3
                } else if ctx.prev_lang == Some(Lang::En) {
                    p.oov_en_in_text
                } else {
                    p.oov_en
                };
                // Названия и имена переменных: «gpt», «cfg», «btn».
                let random = 1.2 + w.len() as f32 * 3.26;
                let fresh = rate + either(lex.lm().cost(w) + 0.4, random);
                if known.is_finite() {
                    fresh
                } else {
                    // «serializers»: множественное число известного слова.
                    let single = decode(w, lang).strip_suffix('s').and_then(|s| lex.lookup(&encode(s, lang)?));
                    let plural = single.map_or(f32::INFINITY, |c| c + 3.0);
                    either(fresh, plural.min(self.compound_cost(w, EN_LETTERS, lex)))
                }
            }
        };
        either(known, unknown - name)
    }

    /// Слово через дефис, все части которого известны: «спорт-клуб», «sub-folder».
    fn compound_cost(&self, w: &[u8], hyphen: u8, lex: &Lexicon) -> f32 {
        if !w.contains(&hyphen) {
            return f32::INFINITY;
        }
        let cost = |part: &[u8]| {
            let known = lex.lookup(part).filter(|_| !part.is_empty());
            if hyphen != EN_LETTERS {
                return known;
            }
            let text = decode(part, Lang::En);
            let short = EN_PREFIXES.contains(&text.as_str()) || EN_SHORT_KEEP.contains(&text.as_str());
            if short { Some(known.unwrap_or(5.0).min(5.0)) } else { known }
        };
        let parts: Option<f32> = w.split(|&c| c == hyphen).map(cost).sum();
        parts.map_or(f32::INFINITY, |c| c + 3.0)
    }

    /// Латиница, внутри которой знаки: «node.js», «options.headers», «k.,k.». Известные
    /// слова считаем словами, остальное — случайными буквами.
    fn chained_cost(&self, core: &[char]) -> f32 {
        const SIGN: f32 = 3.4;
        let part_cost = |part: &[char]| {
            let random = part.len() as f32 * SIGN;
            let word: String = part.iter().collect();
            let known = encode(&word, Lang::En).filter(|w| w.len() >= 3).and_then(|w| self.en.lookup(&w));
            known.map_or(random, |c| c.min(random))
        };
        let signs = core.iter().filter(|c| !is_en_letter(**c)).count();
        3.0 + signs as f32 * SIGN + core.split(|c| !is_en_letter(*c)).map(part_cost).sum::<f32>()
    }

    /// Слова нет в словаре, но оно честно собрано из известных: «видеомониторинга»,
    /// «спорт-клуб», «опубликуется».
    fn derived_cost(&self, w: &[u8]) -> f32 {
        let known = |part: &[u8]| self.ru.lookup(part).filter(|_| !part.is_empty());
        let mut best = f32::INFINITY;
        if w.contains(&RU_LETTERS) {
            return self.compound_cost(w, RU_LETTERS, &self.ru);
        }
        let text = decode(w, Lang::Ru);
        for head in COMBINING {
            let Some(rest) = text.strip_prefix(head) else { continue };
            let rest = rest.strip_prefix('ъ').unwrap_or(rest);
            if rest.chars().count() >= 4 {
                if let Some(c) = encode(rest, Lang::Ru).as_deref().and_then(known) {
                    best = best.min(c + 5.0);
                }
            }
        }
        let word = |s: &str| encode(s, Lang::Ru).as_deref().and_then(known);
        let ends = |s: &str, list: &[&str]| list.iter().any(|e| s.ends_with(e));
        let mut consider = |cost: Option<f32>, extra: f32| best = best.min(cost.map_or(best, |c| c + extra));
        // Возвратная частица: «опубликуется».
        let mut verb = text.as_str();
        for (tail, after_vowel) in [("ся", false), ("сь", true)] {
            let Some(rest) = text.strip_suffix(tail) else { continue };
            let vowel = rest.chars().last().is_some_and(|c| "аеиоуыэюя".contains(c));
            if vowel == after_vowel && rest.chars().count() >= 5 {
                consider(word(rest), 5.0);
                verb = rest;
            }
        }
        if ends(verb, VERB_ENDINGS) {
            for prefix in VERB_PREFIXES {
                let Some(rest) = verb.strip_prefix(prefix) else { continue };
                if rest.chars().count() >= 7 {
                    consider(word(rest), 5.0);
                }
            }
        }
        if let Some(rest) = text.strip_prefix("не").filter(|r| r.chars().count() >= 7 && ends(r, ADJ_ENDINGS)) {
            consider(word(rest), 3.5);
        }
        // «приоритетнее», «скрытость»: от известного прилагательного.
        for tail in ["ее", "ость", "ости", "остью"] {
            let Some(stem) = text.strip_suffix(tail).filter(|s| s.chars().count() >= 4) else { continue };
            for adj in ["ый", "ий", "ой"] {
                consider(word(&format!("{stem}{adj}")), 5.0);
            }
        }
        best
    }

    /// Все объяснения набранного, от самого вероятного. Нужен и программе, и отладке.
    pub fn hypotheses(&self, token: &str, ctx: &Ctx, set: &Settings) -> Vec<Hypothesis> {
        let chars: Vec<char> = token.chars().collect();
        if chars.is_empty() || chars.len() > MAX_WORD + 4 {
            return Vec::new();
        }
        let has_ru = chars.iter().any(|c| is_ru_letter(*c));
        let has_en = chars.iter().any(|c| is_en_letter(*c));
        let mut out = match (has_ru, has_en) {
            (true, false) => self.explain_russian(&chars, ctx, set),
            (false, true) => self.explain_latin(&chars, ctx, set),
            (true, true) if set.layout_switch => self.explain_mixed(&chars, ctx, set),
            _ => Vec::new(),
        };
        out.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        out
    }

    /// Главная функция: чем заменить `token` (слово вместе с прилипшими знаками).
    pub fn analyze(&self, token: &str, ctx: &Ctx, set: &Settings) -> Option<Correction> {
        let hyps = self.hypotheses(token, ctx, set);
        let best = hyps.first()?;
        let fix = best.fix.as_ref()?;
        // Одинаковые ответы, пришедшие разными путями, складываются, а не спорят.
        let mut rest = f32::INFINITY;
        let mut same = best.cost;
        for h in &hyps[1..] {
            match &h.fix {
                Some(f) if f.corrected == fix.corrected => same = either(same, h.cost),
                _ => rest = either(rest, h.cost),
            }
        }
        let odds = rest - same;
        (odds >= fix.odds).then(|| Correction { odds, ..fix.clone() })
    }

    /// Порог для конкретной замены.
    fn bar(&self, len: usize, known: bool, ctx: &Ctx) -> f32 {
        let p = &self.params;
        let mut bar = p.threshold;
        if known {
            bar += p.extra_known;
        }
        if ctx.partial || ctx.no_undo {
            bar += p.extra_blind;
        }
        if len <= 3 {
            bar += p.extra_short;
        }
        bar
    }

    fn evidence(&self, core: &str, set: &Settings) -> f32 {
        let n = set
            .reverts
            .and_then(|r| r.get(&core.to_lowercase()))
            .copied()
            .unwrap_or(0);
        self.params.revert_evidence * n as f32
    }

    /// Набрано кириллицей.
    fn explain_russian(&self, chars: &[char], ctx: &Ctx, set: &Settings) -> Vec<Hypothesis> {
        let is_core = |c: &char| is_ru_letter(*c);
        let l = chars.iter().position(is_core).unwrap_or(0);
        let r = chars.iter().rposition(is_core).map_or(0, |i| i + 1);
        let core: String = chars[l..r].iter().collect();
        let tail: String = chars[r..].iter().collect();
        if !chars[..l].iter().all(|c| OPENING.contains(*c))
            || !tail.chars().all(|c| CLOSING.contains(c))
            || is_user_word(&core, set.user_words)
        {
            return Vec::new();
        }
        let case = case_of(&core);
        let Some(w) = encode(&core, Lang::Ru) else { return Vec::new() };
        if w.len() > MAX_WORD || stretched(&w) || matches!(case, Case::Upper | Case::Mixed) {
            return Vec::new();
        }
        let known = self.ru.lookup(&w).is_some();
        let lang = self.lang_cost(Lang::Ru, ctx.prev_lang);
        let keep = lang + self.keep_cost(&w, Lang::Ru, case, ctx) - self.evidence(&core, set);
        let mut out = vec![Hypothesis { cost: keep, fix: None }];

        if set.autocorrect && w.len() >= set.min_len.max(2) {
            let bar = self.bar(w.len(), known, ctx);
            if let Some(right) = self.habits.get(normal(&core).as_str()) {
                let kind = if right.contains(' ') { CorrectionKind::Split } else { CorrectionKind::Typo };
                let corrected = format!("{}{tail}", preserve_case(&core, right));
                let fix = Correction { original: format!("{core}{tail}"), corrected, kind, switch_to: None, odds: bar };
                // Осознанный откат по-прежнему сильнее.
                let cost = keep - bar - 1.5 + self.evidence(&core, set);
                out.push(Hypothesis { cost, fix: Some(fix) });
                return out;
            }
            for hit in self.ru.search(&w, keep - lang - bar, 5.0) {
                let text = restore_yo(&core, &decode(&hit.word, Lang::Ru));
                let kind = if text.contains(' ') { CorrectionKind::Split } else { CorrectionKind::Typo };
                out.push(Hypothesis {
                    cost: lang + hit.cost,
                    fix: Some(Correction {
                        original: format!("{core}{tail}"),
                        corrected: format!("{}{tail}", preserve_case(&core, &text)),
                        kind,
                        switch_to: None,
                        odds: bar,
                    }),
                });
            }
            if l == 0 && !ctx.partial {
                self.explain_pair(&core, &tail, &w, keep, bar, ctx, set, &mut out);
            }
        }
        if set.layout_switch {
            self.explain_english_in_russian(&core, &tail, known, ctx, &mut out);
            self.explain_tiny_neighbour(&core, &tail, &w, ctx, &mut out);
        }
        out
    }

    /// Слово вместе с предыдущим. Пробел — обычный символ, поэтому один и тот же поиск
    /// находит и лишний пробел («при вет»), и подсказку соседа («не зеаю» → «не знаю»).
    #[allow(clippy::too_many_arguments)]
    fn explain_pair(
        &self,
        core: &str,
        tail: &str,
        w: &[u8],
        keep: f32,
        bar: f32,
        ctx: &Ctx,
        set: &Settings,
        out: &mut Vec<Hypothesis>,
    ) {
        let Some(prev) = ctx.prev else { return };
        let Some(pw) = encode(prev, Lang::Ru) else { return };
        if pw.is_empty()
            || stretched(&pw)
            || pw.len() + w.len() >= MAX_WORD
            || matches!(case_of(prev), Case::Mixed)
            || (case_of(prev) == Case::Upper && pw.len() > 1)
            || is_user_word(prev, set.user_words)
        {
            return;
        }
        let mut typed = pw.clone();
        typed.extend(encode(" ", Lang::Ru).unwrap_or_default());
        typed.extend_from_slice(w);
        // Пара целиком против «предыдущее слово верное»: вычитаем его цену, чтобы
        // сравнивать на одной шкале с объяснениями одного слова.
        let shift = self.lang_cost(Lang::Ru, ctx.prev_lang)
            - (self.keep_cost(&pw, Lang::Ru, case_of(prev), &Ctx::default()) - self.evidence(prev, set));
        if let Some(c) = self.ru.lookup(&typed) {
            out.push(Hypothesis { cost: c + shift, fix: None });
        }
        let prev_known = self.ru.lookup(&pw).is_some();
        for hit in self.ru.search(&typed, keep - shift - bar, 4.0) {
            let text = decode(&hit.word, Lang::Ru);
            let (original, corrected, kind, odds) = match text.split_once(' ') {
                Some((a, b)) => {
                    let b = if encode(b, Lang::Ru).as_deref() == Some(w) {
                        core.to_string()
                    } else {
                        preserve_case(core, &restore_yo(core, b))
                    };
                    if encode(a, Lang::Ru).as_deref() == Some(&pw[..]) {
                        (format!("{core}{tail}"), format!("{b}{tail}"), CorrectionKind::Typo, bar)
                    } else if prev_known {
                        // «языка программирования» верно, хотя «язык программирования» чаще:
                        // верное слово из-за одного соседа не меняем.
                        continue;
                    } else {
                        let a = preserve_case(prev, &restore_yo(prev, a));
                        (format!("{prev} {core}{tail}"), format!("{a} {b}{tail}"), CorrectionKind::Typo, bar + 1.0)
                    }
                }
                None => (
                    format!("{prev} {core}{tail}"),
                    match text.split_once('-') {
                        // «Лос Анджелес» → «Лос-Анджелес»: регистр у каждой половины свой.
                        Some((a, b)) if !b.contains('-') => {
                            format!("{}-{}{tail}", preserve_case(prev, a), preserve_case(core, b))
                        }
                        _ => format!("{}{tail}", preserve_case(prev, &text)),
                    },
                    CorrectionKind::Join,
                    bar + 1.0,
                ),
            };
            out.push(Hypothesis {
                cost: hit.cost + shift,
                fix: Some(Correction { original, corrected, kind, switch_to: None, odds }),
            });
        }
    }

    /// «я yt знаю» → «я не знаю»: само по себе «yt» ничего не доказывает, но вместе со
    /// следующим словом получается частое сочетание.
    fn explain_tiny_neighbour(&self, core: &str, tail: &str, w: &[u8], ctx: &Ctx, out: &mut Vec<Hypothesis>) {
        let Some(tiny) = ctx.prev_tiny_latin else { return };
        let alt = switch_layout(tiny, Lang::Ru);
        if !RU_SHORT.contains(&normal(&alt).as_str()) || EN_SHORT_KEEP.contains(&tiny.to_lowercase().as_str()) {
            return;
        }
        let phrase = encode(&alt, Lang::Ru).zip(encode(" ", Lang::Ru)).map(|(a, s)| [&a[..], &s[..], w].concat());
        let Some(cost) = phrase.and_then(|p| self.ru.lookup(&p)) else { return };
        let Some(latin) = encode(tiny, Lang::En) else { return };
        let as_is = self.params.lang_switch
            + self.keep_cost(&latin, Lang::En, Case::Lower, &Ctx { prose_only: ctx.prose_only, ..Ctx::default() });
        out.push(Hypothesis {
            cost: cost + self.params.layout_slip - as_is,
            fix: Some(Correction {
                original: format!("{tiny} {core}{tail}"),
                corrected: format!("{alt} {core}{tail}"),
                kind: CorrectionKind::Layout,
                switch_to: None,
                // Частое сочетание — довод сильнее обычного, порог чуть ниже.
                odds: self.bar(w.len().max(4), false, ctx) - self.params.phrase_bonus,
            }),
        });
    }

    /// «руддщ» → «hello»: английское слово в русской раскладке.
    fn explain_english_in_russian(
        &self,
        core: &str,
        tail: &str,
        known: bool,
        ctx: &Ctx,
        out: &mut Vec<Hypothesis>,
    ) {
        let switched = switch_layout(core, Lang::En);
        let word = switched.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
        let after = &switched[word.len()..];
        let n = word.chars().count();
        if n == 0 || !word.chars().all(|c| c.is_ascii_alphabetic()) {
            return;
        }
        let low = word.to_lowercase();
        let short_ok = low == "i" || low == "a" || EN_SHORT_KEEP.contains(&low.as_str());
        if n <= 2 && (!short_ok || (n == 1 && !ctx.wrong_layout)) {
            return;
        }
        // Верное русское слово в русском тексте: переводить его в «hey» не с чего.
        if known && ctx.prev_lang == Some(Lang::Ru) && !ctx.wrong_layout {
            return;
        }
        let Some(w) = encode(word, Lang::En) else { return };
        let Some(prior) = self.en.lookup(&w) else { return };
        let layout = self.layout_cost(Lang::Ru, ctx);
        let after: String = after.chars().map(|c| if c == '/' { '.' } else { c }).collect();
        let tail_new: String = tail.chars().map(|c| switch_punct(c, Lang::En)).collect();
        out.push(Hypothesis {
            cost: self.lang_cost(Lang::En, ctx.prev_lang) + layout + prior,
            fix: Some(Correction {
                original: format!("{core}{tail}"),
                corrected: format!("{word}{after}{tail_new}"),
                kind: CorrectionKind::Layout,
                switch_to: Some(Lang::En),
                odds: self.bar(n.max(4), known, ctx),
            }),
        });
    }

    /// «gривет»: раскладку переключили на ходу, и начало слова осталось латиницей.
    fn explain_mixed(&self, chars: &[char], ctx: &Ctx, set: &Settings) -> Vec<Hypothesis> {
        let r = chars.iter().rposition(|c| c.is_alphabetic()).map_or(0, |i| i + 1);
        let core: String = chars[..r].iter().collect();
        let tail: String = chars[r..].iter().collect();
        let alt = switch_layout(&core, Lang::Ru);
        if r < 3
            || !tail.chars().all(|c| CLOSING.contains(c))
            || matches!(case_of(&alt), Case::Upper | Case::Mixed)
            || is_user_word(&core, set.user_words)
        {
            return Vec::new();
        }
        let Some(prior) = encode(&alt, Lang::Ru).and_then(|w| self.ru.lookup(&w)) else {
            return Vec::new();
        };
        vec![
            Hypothesis { cost: 2.0 + r as f32 * 3.4, fix: None },
            Hypothesis {
                cost: prior + 2.0,
                fix: Some(Correction {
                    original: format!("{core}{tail}"),
                    corrected: format!("{alt}{tail}"),
                    kind: CorrectionKind::Layout,
                    switch_to: None,
                    odds: self.bar(r, false, ctx),
                }),
            },
        ]
    }

    /// Набрано латиницей.
    fn explain_latin(&self, chars: &[char], ctx: &Ctx, set: &Settings) -> Vec<Hypothesis> {
        let n = chars.len();
        let l = chars.iter().position(|c| is_en_letter(*c)).unwrap_or(0);
        let r = chars.iter().rposition(|c| is_en_letter(*c)).map_or(0, |i| i + 1);
        let core: String = chars[l..r].iter().collect();
        let low = core.to_lowercase();
        if is_user_word(&core, set.user_words) {
            return Vec::new();
        }
        let case = case_of(&core);
        if matches!(case, Case::Upper | Case::Mixed) && core.chars().all(is_en_letter) {
            return Vec::new();
        }
        let lang = self.lang_cost(Lang::En, ctx.prev_lang);
        let encoded = encode(&core, Lang::En).filter(|w| w.len() <= MAX_WORD);
        let plain = encoded.is_some() && core.chars().all(|c| is_en_letter(c) || c == '-');
        let keep_word = match &encoded {
            Some(_) if EN_SHORT_KEEP.contains(&low.as_str()) => 2.0,
            Some(w) => self.keep_cost(w, Lang::En, case, ctx),
            None => self.chained_cost(&chars[l..r]),
        };
        let edges = edge_cost(&chars[..l], true) + edge_cost(&chars[r..], false);
        let keep = lang + keep_word + edges - self.evidence(&core, set);
        let mut out = vec![Hypothesis { cost: keep, fix: None }];

        if set.layout_switch {
            self.explain_russian_in_latin(chars, keep, ctx, &mut out);
        }
        let framed = chars[..l].iter().all(|c| OPENING.contains(*c))
            && chars[r..].iter().all(|c| CLOSING.contains(*c));
        if set.autocorrect && !ctx.prose_only && plain && framed && r - l >= set.min_len.max(2) {
            let w = encoded.unwrap_or_default();
            let known = self.en.lookup(&w).is_some();
            let tail: String = chars[r..n].iter().collect();
            // Латиница посреди русского текста — чаще название, чем опечатка.
            let foreign = if ctx.prev_lang == Some(Lang::Ru) { self.params.extra_foreign } else { 0.0 };
            let bar = self.bar(w.len(), known, ctx) + foreign;
            for hit in self.en.search(&w, keep - lang - edges - bar, 5.0) {
                let text = decode(&hit.word, Lang::En);
                // Дефис поставили нарочно: верны и «sub-folder», и «subfolder».
                if core.contains('-') && text == low.replace('-', "") {
                    continue;
                }
                let kind = if text.contains(' ') { CorrectionKind::Split } else { CorrectionKind::Typo };
                out.push(Hypothesis {
                    cost: lang + edges + hit.cost,
                    fix: Some(Correction {
                        original: format!("{core}{tail}"),
                        corrected: format!("{}{tail}", preserve_case(&core, &text)),
                        kind,
                        switch_to: None,
                        odds: bar,
                    }),
                });
            }
        }
        out
    }

    /// «ghbdtn» → «привет»: русское слово в английской раскладке. Буквы х ъ ж э б ю ё
    /// сидят на знаках, поэтому пробуем разные границы: где кончается слово и
    /// начинается настоящая пунктуация.
    fn explain_russian_in_latin(
        &self,
        chars: &[char],
        keep: f32,
        ctx: &Ctx,
        out: &mut Vec<Hypothesis>,
    ) {
        let n = chars.len();
        // «`имя`» — это код, а не буквы «ё».
        if chars.iter().filter(|c| **c == '`').count() > 1 {
            return;
        }
        let base = self.layout_cost(Lang::En, ctx) + self.lang_cost(Lang::Ru, ctx.prev_lang);
        for lead in 0..=2usize.min(n) {
            if !chars[..lead].iter().all(|c| OPENING.contains(*c)) {
                break;
            }
            for cut in 0..=3usize.min(n - lead) {
                let (word, tail) = (&chars[lead..n - cut], &chars[n - cut..]);
                if word.is_empty() || !tail.iter().all(|c| CLOSING.contains(*c) || "/&^$".contains(*c)) {
                    break;
                }
                let raw: String = word.iter().collect();
                let alt = switch_layout(&raw, Lang::Ru);
                if !alt.chars().all(|c| is_ru_letter(c) || c == '-')
                    || !alt.chars().next().map_or(false, is_ru_letter)
                    || !alt.chars().last().map_or(false, is_ru_letter)
                    || !raw.chars().any(is_en_letter)
                {
                    continue;
                }
                let case = case_of(&alt);
                if matches!(case, Case::Mixed) || (case == Case::Upper && word.len() > 1) {
                    continue;
                }
                let Some(w) = encode(&alt, Lang::Ru) else { continue };
                let len = w.len();
                if len > MAX_WORD {
                    continue;
                }
                if len <= 2 {
                    let ok = RU_SHORT.contains(&normal(&alt).as_str());
                    if !ok || (len == 1 && !(ctx.wrong_layout && ctx.prev_lang == Some(Lang::Ru))) {
                        continue;
                    }
                }
                let cost = base + edge_cost(&chars[..lead], true) + edge_cost(tail, false);
                // «yt» в одиночку — слабый довод: дождёмся следующего слова, тогда
                // переведём оба. В коде короткая латиница — ещё и имена переменных.
                let weak = !ctx.wrong_layout && (len <= 2 || (ctx.prose_only && len <= 4));
                let bar = self.bar(len.max(4), false, ctx) + if weak { self.params.extra_code } else { 0.0 };
                let new_tail: String = tail.iter().map(|c| switch_punct(*c, Lang::Ru)).collect();
                let original: String = chars[lead..].iter().collect();
                let mut push = |cost: f32, text: String| {
                    out.push(Hypothesis {
                        cost,
                        fix: Some(Correction {
                            original: original.clone(),
                            corrected: format!("{text}{new_tail}"),
                            kind: CorrectionKind::Layout,
                            switch_to: Some(Lang::Ru),
                            odds: bar,
                        }),
                    });
                };
                if let Some(prior) = self.ru.lookup(&w) {
                    push(cost + prior, alt.clone());
                } else if len >= 4 {
                    // Незнакомое слово узнаём только по буквам: если русским его делают
                    // знаки («<kbd», «...args», «data['foo']»), это код.
                    let signs = word.iter().filter(|c| !is_en_letter(**c)).count();
                    if signs * 4 <= word.len() && is_en_letter(word[0]) && !word.contains(&'`') {
                        push(cost + self.keep_cost(&w, Lang::Ru, case, ctx), alt.clone());
                    }
                    for hit in self.ru.search(&w, keep - cost - bar, 5.0) {
                        let text = preserve_case(&alt, &restore_yo(&alt, &decode(&hit.word, Lang::Ru)));
                        push(cost + hit.cost, text);
                    }
                }
            }
        }
    }

    /// Упрощённый вход: одно слово без окружения.
    pub fn correct(
        &self,
        word: &str,
        user_words: &HashSet<String>,
        autocorrect: bool,
        layout_switch: bool,
        min_len: usize,
    ) -> Option<Correction> {
        self.correct_with_context(word, user_words, autocorrect, layout_switch, min_len, None)
    }

    pub fn correct_with_context(
        &self,
        word: &str,
        user_words: &HashSet<String>,
        autocorrect: bool,
        layout_switch: bool,
        min_len: usize,
        prev_lang: Option<Lang>,
    ) -> Option<Correction> {
        let ctx = Ctx { prev_lang, sentence_start: true, ..Ctx::default() };
        let set = Settings { user_words, reverts: None, autocorrect, layout_switch, min_len };
        self.analyze(word, &ctx, &set)
    }
}
