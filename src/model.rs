//! Вероятностная модель набора: «зашумлённый канал» (теорема Байеса).
//!
//! Человек хотел набрать слово `c`, а на экране оказалось `w`. Тогда
//!
//! ```text
//! P(c | w) ∝ P(c) · P(w | c)
//!            ───    ────────
//!            насколько   насколько вероятен
//!            часто слово именно такой промах
//!            встречается пальцев
//! ```
//!
//! Все величины хранятся как цена в натах: `cost = −ln P`. Умножение вероятностей
//! превращается в сложение цен, «самое вероятное» — в «самое дешёвое».

use crate::keyboard_geo::{hand, key_distance, Hand, Lang};

/// Алфавит модели: буквы (ё приравнена к е), дефис и пробел; в английском ещё апостроф.
/// Дефис и пробел — равноправные символы: «потомучто» — это «потому что», где
/// пропущен один символ, а «ктонибудь» — «кто-нибудь» без дефиса.
const RU_ALPHABET: &str = "абвгдежзийклмнопрстуфхцчшщъыьэюя- ";
const EN_ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz- '";
pub const RU_LETTERS: u8 = 32;
pub const EN_LETTERS: u8 = 26;

/// Номера русских букв, у которых есть свои правила.
const S: u8 = 17;
const T: u8 = 18;
const HARD: u8 = 26;
const SOFT: u8 = 28;

/// Предельная длина слова, которое программа берётся исправлять.
pub const MAX_WORD: usize = 32;

/// Ширина полосы динамики: длины набранного и задуманного различаются не больше.
const BAND: usize = 3;

/// Номер символа в алфавите модели, либо `None` для всего остального.
#[inline]
pub fn letter_index(ch: char, lang: Lang) -> Option<u8> {
    let low = match ch {
        'ё' | 'Ё' => 'е',
        c => c.to_lowercase().next().unwrap_or(c),
    };
    match (lang, low) {
        (Lang::Ru, 'а'..='я') => Some((low as u32 - 'а' as u32) as u8),
        (Lang::Ru, '-') => Some(RU_LETTERS),
        (Lang::Ru, ' ') => Some(RU_LETTERS + 1),
        (Lang::En, 'a'..='z') => Some(low as u8 - b'a'),
        (Lang::En, '-') => Some(EN_LETTERS),
        (Lang::En, ' ') => Some(EN_LETTERS + 1),
        (Lang::En, '\'') => Some(EN_LETTERS + 2),
        _ => None,
    }
}

#[inline]
fn alphabet(lang: Lang) -> &'static str {
    match lang {
        Lang::Ru => RU_ALPHABET,
        Lang::En => EN_ALPHABET,
    }
}

#[inline]
pub fn alphabet_len(lang: Lang) -> usize {
    match lang {
        Lang::Ru => RU_LETTERS as usize + 2,
        Lang::En => EN_LETTERS as usize + 3,
    }
}

#[inline]
fn letters_num(lang: Lang) -> u8 {
    match lang {
        Lang::Ru => RU_LETTERS,
        Lang::En => EN_LETTERS,
    }
}

/// Слово → номера символов. `None`, если в нём есть что-то вне алфавита.
pub fn encode(word: &str, lang: Lang) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(word.len());
    for ch in word.chars() {
        out.push(letter_index(ch, lang)?);
    }
    Some(out)
}

pub fn decode(idx: &[u8], lang: Lang) -> String {
    let abc: Vec<char> = alphabet(lang).chars().collect();
    idx.iter().map(|&i| abc[i as usize]).collect()
}

/// Параметры модели. Частоты типов ошибок оценены на открытых корпусах реальных
/// опечаток (RuSpellRU, GitHubTypoCorpusRu, MultidomainGold) со сдвигом в сторону
/// быстрого набора вслепую: там чаще переставляют буквы, а не путают «и» с «е».
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Перестановка соседних букв («првиет»), руки разные / рука одна.
    pub swap_alt: f32,
    pub swap_same: f32,
    /// Пропущенная буква; пропущена одна из сдвоенных («рассеяный»).
    pub omit: f32,
    pub omit_double: f32,
    /// Пропущенный пробел («незнаю»), дефис («чтото»), апостроф («dont»).
    pub omit_space: f32,
    pub omit_hyphen: f32,
    /// Дефис вместо пробела («по-умолчанию»), пробел вместо дефиса («кто нибудь»),
    /// буква вместо пробела или пробел вместо буквы.
    pub hyphen_for_space: f32,
    pub space_for_hyphen: f32,
    pub space_miss: f32,
    /// Лишняя буква: клавиша сработала дважды / задета соседняя / посторонняя.
    pub extra_double: f32,
    pub extra_near: f32,
    pub extra_far: f32,
    /// «ь» вместо «ъ» («обьект») и лишний «ь» в «-ться» («хочеться») — ошибки не
    /// пальцев, а правописания, и потому частые.
    pub soft_for_hard: f32,
    pub soft_in_tsya: f32,
    /// Общая цена замены буквы; распределение по буквам — ниже.
    pub sub: f32,
    /// Доли причин замены: промах пальца, созвучие, прочее (в сумме 1).
    pub mix_geo: f32,
    pub mix_phon: f32,
    pub mix_any: f32,
    /// Разброс попадания пальца в ширинах клавиши (σ гауссова промаха).
    pub sigma: f32,
    /// В первой букве ошибаются в e^first раз реже.
    pub first: f32,
    /// Цена того, что задуманного слова просто нет в словаре.
    pub oov_ru: f32,
    pub oov_en: f32,
    /// То же для латиницы сразу после английского слова: идёт английский текст.
    pub oov_en_in_text: f32,
    /// Слово с заглавной буквы в середине фразы — скорее имя, чем опечатка.
    pub name_bonus: f32,
    /// Слово набрано в чужой раскладке. Раскладка — состояние клавиатуры, поэтому цена
    /// зависит от предыдущего слова: неизвестно какого / набранного в той же раскладке
    /// (после «github» забыли переключиться) / в другой (перескочили без причины) /
    /// тоже чужого.
    pub layout: f32,
    pub layout_forgot: f32,
    pub layout_slip: f32,
    pub layout_again: f32,
    /// Смена языка между соседними словами и её отсутствие.
    pub lang_switch: f32,
    pub lang_same: f32,
    /// Случайный пробел внутри слова.
    pub stray_space: f32,
    /// Один осознанный откат во столько раз (e^x) повышает шанс, что слово верное.
    pub revert_evidence: f32,
    /// Порог решения: логарифм шансов «исправление : всё остальное».
    pub threshold: f32,
    /// Надбавки к порогу.
    pub extra_known: f32,
    pub extra_blind: f32,
    pub extra_short: f32,
    /// Короткое латинское слово в редакторе кода: скорее имя переменной.
    pub extra_code: f32,
    /// Английское слово посреди русского текста: скорее название, чем опечатка.
    pub extra_foreign: f32,
    /// Скидка с порога, когда перевод короткого слова даёт частое сочетание: «e меня».
    pub phrase_bonus: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            swap_alt: 5.1,
            swap_same: 5.8,
            omit: 5.4,
            omit_double: 3.4,
            omit_space: 5.5,
            omit_hyphen: 4.5,
            hyphen_for_space: 5.5,
            space_for_hyphen: 4.0,
            space_miss: 10.0,
            extra_double: 6.0,
            extra_near: 8.0,
            extra_far: 9.4,
            soft_for_hard: 3.0,
            soft_in_tsya: 3.0,
            sub: 5.3,
            mix_geo: 0.40,
            mix_phon: 0.45,
            mix_any: 0.15,
            sigma: 0.60,
            first: 1.2,
            oov_ru: 4.5,
            oov_en: 1.2,
            oov_en_in_text: 3.0,
            name_bonus: 7.0,
            layout: 4.0,
            layout_forgot: 2.5,
            layout_slip: 5.5,
            layout_again: 0.4,
            lang_switch: 2.0,
            lang_same: 0.15,
            stray_space: 7.0,
            revert_evidence: 2.4,
            threshold: 2.2,
            extra_known: 2.0,
            extra_blind: 1.5,
            extra_short: 1.0,
            extra_code: 1.5,
            extra_foreign: 2.0,
            phrase_bonus: 0.8,
        }
    }
}

/// Созвучные и сходные по написанию пары: (буквы, вес). Вес — относительная частота
/// замены, посчитанная по корпусам опечаток.
const PHON_RU: &[(char, char, f32)] = &[
    ('и', 'е', 1.0), ('о', 'а', 1.0),
    ('я', 'е', 0.45), ('ш', 'щ', 0.55), ('ч', 'ш', 0.35), ('ь', 'ъ', 0.8), ('э', 'е', 0.6),
    ('з', 'с', 0.35), ('и', 'ы', 0.3), ('й', 'и', 0.25), ('а', 'е', 0.15), ('о', 'е', 0.25),
    ('я', 'и', 0.2), ('я', 'а', 0.2), ('д', 'т', 0.2), ('б', 'п', 0.15), ('в', 'ф', 0.25),
    ('г', 'к', 0.12), ('ж', 'ш', 0.15), ('г', 'в', 0.08), ('у', 'ю', 0.15), ('ч', 'щ', 0.1),
    ('о', 'у', 0.06), ('ь', 'и', 0.1), ('ц', 'с', 0.06), ('ы', 'о', 0.05),
];

const PHON_EN: &[(char, char, f32)] = &[
    ('e', 'i', 0.8), ('a', 'e', 0.8), ('i', 'y', 0.4), ('o', 'a', 0.5), ('o', 'u', 0.4),
    ('s', 'c', 0.5), ('s', 'z', 0.5), ('c', 'k', 0.4), ('i', 'a', 0.4), ('e', 'o', 0.3),
    ('u', 'a', 0.2), ('d', 't', 0.2), ('b', 'p', 0.1), ('v', 'w', 0.2), ('f', 'v', 0.1),
    ('m', 'n', 0.2), ('g', 'j', 0.2),
];

/// Цены отдельных промахов для одного языка, посчитанные один раз при запуске.
pub struct Channel {
    pub lang: Lang,
    pub p: Params,
    n: usize,
    /// Букв без знаков: символы с номером `real` и дальше — дефис, пробел, апостроф.
    real: u8,
    /// `sub[надо * n + набрано]`
    sub: Vec<f32>,
    near: Vec<bool>,
    alt_hands: Vec<bool>,
}

impl Channel {
    pub fn new(lang: Lang, p: Params) -> Self {
        let n = alphabet_len(lang);
        let letters: Vec<char> = alphabet(lang).chars().collect();
        let real = letters_num(lang) as usize;
        let phon_table = match lang {
            Lang::Ru => PHON_RU,
            Lang::En => PHON_EN,
        };
        let phon = |a: char, b: char| -> f32 {
            phon_table
                .iter()
                .find(|(x, y, _)| (*x == a && *y == b) || (*x == b && *y == a))
                .map_or(0.0, |t| t.2)
        };
        let mut sub = vec![0.0f32; n * n];
        let mut near = vec![false; n * n];
        let mut alt_hands = vec![false; n * n];
        for (i, &a) in letters.iter().enumerate() {
            if i >= real {
                for (j, &b) in letters.iter().enumerate() {
                    if i != j {
                        sub[i * n + j] = match (a, b) {
                            (' ', '-') => p.hyphen_for_space,
                            ('-', ' ') => p.space_for_hyphen,
                            (' ', _) => p.space_miss,
                            _ => 12.0,
                        };
                    }
                }
                continue;
            }
            // Промах пальца: двумерный гаусс вокруг нужной клавиши.
            let geo: Vec<f32> = letters
                .iter()
                .map(|&b| {
                    if a == b || !b.is_alphabetic() {
                        return 0.0;
                    }
                    let d = key_distance(a, b, lang);
                    (-(d * d) / (2.0 * p.sigma * p.sigma)).exp()
                })
                .collect();
            let geo_sum: f32 = geo.iter().sum::<f32>().max(1e-9);
            // Созвучие нормируем на самую «опасную» букву, чтобы у букв без пары
            // не появлялась ошибка из ниоткуда.
            let phon_sum: f32 = letters.iter().map(|&b| phon(a, b)).sum::<f32>().max(1.0);
            for (j, &b) in letters.iter().enumerate() {
                if i == j {
                    continue;
                }
                let q = p.mix_geo * geo[j] / geo_sum
                    + p.mix_phon * phon(a, b) / phon_sum
                    + p.mix_any / (n as f32 - 1.0);
                sub[i * n + j] = if b == ' ' { p.space_miss } else { p.sub - q.max(1e-6).ln() };
                near[i * n + j] = key_distance(a, b, lang) <= 1.35;
                alt_hands[i * n + j] = hand(a, lang) != Hand::Unknown
                    && hand(b, lang) != Hand::Unknown
                    && hand(a, lang) != hand(b, lang);
            }
        }
        if lang == Lang::Ru {
            sub[HARD as usize * n + SOFT as usize] = p.soft_for_hard;
        }
        Self { lang, p, n, real: letters_num(lang), sub, near, alt_hands }
    }

    #[inline]
    pub fn sub_cost(&self, want: u8, typed: u8) -> f32 {
        self.sub[want as usize * self.n + typed as usize]
    }

    #[inline]
    pub fn swap_cost(&self, a: u8, b: u8) -> f32 {
        if self.alt_hands[a as usize * self.n + b as usize] {
            self.p.swap_alt
        } else {
            self.p.swap_same
        }
    }

    #[inline]
    pub fn omit_cost(&self, prev: Option<u8>, ch: u8) -> f32 {
        if ch >= self.real {
            return if ch == self.real + 1 { self.p.omit_space } else { self.p.omit_hyphen };
        }
        if prev == Some(ch) {
            self.p.omit_double
        } else {
            self.p.omit
        }
    }

    /// Цена лишней буквы на каждой позиции набранного слова.
    pub fn extra_costs(&self, typed: &[u8]) -> Vec<f32> {
        (0..typed.len())
            .map(|k| {
                let ch = typed[k];
                if ch == self.real + 1 {
                    return self.p.stray_space;
                }
                if self.lang == Lang::Ru && ch == SOFT && k > 0 && typed[k - 1] == T && typed.get(k + 1) == Some(&S) {
                    return self.p.soft_in_tsya;
                }
                let neighbours = [k.checked_sub(1).map(|i| typed[i]), typed.get(k + 1).copied()];
                let mut cost = self.p.extra_far;
                for nb in neighbours.into_iter().flatten() {
                    if nb >= self.real {
                        continue;
                    }
                    if nb == ch {
                        return self.p.extra_double + if k == 0 { self.p.first } else { 0.0 };
                    }
                    if self.near[nb as usize * self.n + ch as usize] {
                        cost = self.p.extra_near;
                    }
                }
                cost + if k == 0 { self.p.first } else { 0.0 }
            })
            .collect()
    }

    /// −ln P(набрано | надо): взвешенное расстояние Дамерау–Левенштейна.
    /// Эталон для проверки быстрого поиска по словарю и поиск по личным словам.
    pub fn cost(&self, typed: &[u8], want: &[u8]) -> f32 {
        let extra = self.extra_costs(typed);
        let mut row = Row::start(&extra);
        let mut prev_row = row;
        let mut prev: Option<u8> = None;
        for (j, &ch) in want.iter().enumerate() {
            let next = self.next_row(typed, &extra, &prev_row, &row, prev, ch, j);
            prev_row = row;
            row = next;
            prev = Some(ch);
        }
        row.v[typed.len()]
    }

    /// Следующая строка динамики: к задуманному слову добавлена буква `ch` под номером `j`.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn next_row(
        &self,
        typed: &[u8],
        extra: &[f32],
        prev_row: &Row,
        row: &Row,
        prev: Option<u8>,
        ch: u8,
        j: usize,
    ) -> Row {
        let n = typed.len();
        let first = if j == 0 { self.p.first } else { 0.0 };
        let omit = self.omit_cost(prev, ch) + first;
        let mut out = Row { v: [f32::INFINITY; MAX_WORD + 1], min: 0.0 };
        if j < BAND {
            out.v[0] = row.v[0] + omit;
        }
        let mut min = out.v[0];
        for i in (j + 1).saturating_sub(BAND).max(1)..=n.min(j + 1 + BAND) {
            let t = typed[i - 1];
            let step = if t == ch { 0.0 } else { self.sub_cost(ch, t) + first };
            let mut v = (row.v[i - 1] + step)
                .min(row.v[i] + omit)
                .min(out.v[i - 1] + extra[i - 1]);
            if i > 1 && j > 0 {
                if let Some(p) = prev {
                    if t == p && typed[i - 2] == ch && p != ch {
                        let head = if j == 1 { self.p.first * 0.5 } else { 0.0 };
                        v = v.min(prev_row.v[i - 2] + self.swap_cost(p, ch) + head);
                    }
                }
            }
            out.v[i] = v;
            min = min.min(v);
        }
        out.min = min;
        out
    }
}

/// Строка динамического программирования и её минимум.
#[derive(Clone, Copy)]
pub struct Row {
    pub v: [f32; MAX_WORD + 1],
    pub min: f32,
}

impl Row {
    pub fn start(extra: &[f32]) -> Self {
        let mut v = [f32::INFINITY; MAX_WORD + 1];
        v[0] = 0.0;
        for (i, e) in extra.iter().enumerate() {
            v[i + 1] = v[i] + e;
        }
        Self { v, min: 0.0 }
    }
}

/// Буквенная модель: насколько строка похожа на слово этого языка. Каждая буква
/// предсказывается по трём предыдущим. Нужна, чтобы отличить незнакомое, но настоящее
/// слово («созвон», «оверсайз») от каши («сеглдня»).
pub struct CharLm {
    n: usize,
    /// Цена четвёртой буквы при трёх предыдущих, в 1/16 ната. Символ `n` — край слова.
    t: Vec<u8>,
}

const LM_SCALE: f32 = 16.0;
/// Сколько букв, вместе с предсказываемой, видит модель.
const LM_ORDER: usize = 4;

impl CharLm {
    /// Равномерная модель — запасной вариант, когда обучать не на чем.
    pub fn uniform(lang: Lang) -> Self {
        let n = alphabet_len(lang);
        let c = (((n + 1) as f32).ln() * LM_SCALE) as u8;
        Self { n, t: vec![c; (n + 1).pow(LM_ORDER as u32)] }
    }

    pub fn from_bytes(lang: Lang, bytes: &[u8]) -> Option<Self> {
        let n = alphabet_len(lang);
        (bytes.len() == (n + 1).pow(LM_ORDER as u32)).then(|| Self { n, t: bytes.to_vec() })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.t
    }

    /// Обучение со сглаживанием Уиттена–Белла: чем разнообразнее продолжения у
    /// контекста, тем больше доверия более короткому контексту.
    pub fn train<'a>(lang: Lang, words: impl Iterator<Item = (&'a [u8], f32)>) -> Self {
        let n = alphabet_len(lang);
        let s = n + 1;
        let size = s.pow(LM_ORDER as u32);
        let mut counts = vec![0.0f32; size];
        for (w, weight) in words {
            let mut at = (0..LM_ORDER).fold(0, |a, _| a * s + n);
            for &ch in w.iter().chain(std::iter::once(&(n as u8))) {
                at = (at * s + ch as usize) % size;
                counts[at] += weight;
            }
        }
        // Счётчики коротких контекстов — суммы по самой дальней букве.
        let mut levels = vec![counts];
        for _ in 1..LM_ORDER {
            let last = &levels[levels.len() - 1];
            let part = last.len() / s;
            let shorter = (0..part).map(|i| (0..s).map(|a| last[a * part + i]).sum()).collect();
            levels.push(shorter);
        }
        let mut lower = vec![1.0 / s as f32; s];
        for level in levels.iter().rev() {
            let mut p = vec![0.0f32; level.len()];
            for (ctx, row) in level.chunks(s).enumerate() {
                let total: f32 = row.iter().sum();
                let kinds = row.iter().filter(|&&v| v > 0.0).count().max(1) as f32;
                // Тот же контекст без самой дальней буквы.
                let base = ctx * s % lower.len();
                for c in 0..s {
                    p[ctx * s + c] = (row[c] + kinds * lower[base + c]) / (total + kinds);
                }
            }
            lower = p;
        }
        let t = lower.iter().map(|p| (-p.max(1e-7).ln() * LM_SCALE).round().min(255.0) as u8).collect();
        Self { n, t }
    }

    /// −ln P(строка) вместе с концом слова.
    pub fn cost(&self, w: &[u8]) -> f32 {
        let s = self.n + 1;
        let mut at = (0..LM_ORDER).fold(0, |a, _| a * s + self.n);
        let mut sum = 0u32;
        for &ch in w.iter().chain(std::iter::once(&(self.n as u8))) {
            at = (at * s + ch as usize) % self.t.len();
            sum += u32::from(self.t[at]);
        }
        sum as f32 / LM_SCALE
    }
}

/// ln(e^−a + e^−b) со знаком цены: «или то, или другое».
#[inline]
pub fn either(a: f32, b: f32) -> f32 {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    if hi - lo > 20.0 || !hi.is_finite() {
        lo
    } else {
        lo - (1.0 + (lo - hi).exp()).ln()
    }
}
