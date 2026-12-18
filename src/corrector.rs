use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;

use fst::raw::{Fst, Node};
use fst::MapBuilder;

use crate::keyboard_geo::{
    detect_script, is_adjacent, is_extra_layout_char, preserve_case, switch_layout, Lang, Script,
};

const MAX_COST_SHORT: f32 = 0.85;  // длина 3–4
const MAX_COST_MEDIUM: f32 = 1.45; // длина 5–6
const MAX_COST_LONG: f32 = 1.85;   // длина 7+

const EN_SHORT_KEEP: &[&str] = &[
    "ok", "ai", "it", "id", "js", "ts", "py", "rs", "go", "no", "to", "in", "is", "on", "at",
    "of", "or", "by", "as", "we", "he", "me", "my", "up", "do", "so", "if", "be", "an", "us",
    "tv", "pc", "os", "ui", "ux", "db", "ip", "vk", "tg", "pr", "ci", "cd", "ml", "dl", "cv",
    "am", "vs",
];

const RU_SHORT_LAYOUT: &[&str] = &[
    "у", "в", "и", "с", "о", "я", "к", "а",
    "не", "на", "по", "за", "из", "от", "до", "то", "да", "но", "ты", "мы", "вы", "он", "её",
    "их", "им", "бы", "ли", "же", "ну", "ни", "со", "ко", "во", "об", "уж", "эй", "ах", "ох",
];

const RU_SPLIT_PREFIXES: &[&str] = &[
    "в", "к", "с", "у", "о", "не", "ни", "на", "по", "за", "из", "от", "до", "при", "про",
    "без", "под", "над", "для", "как", "так", "что",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionKind {
    Typo,
    Layout,
    Split,
    Join,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub original: String,
    pub corrected: String,
    pub kind: CorrectionKind,
}

#[inline]
fn sub_cost_fn(ca: char, cb: char, lang: Lang) -> f32 {
    if ca == cb {
        0.0
    } else if lang == Lang::Ru && ((ca == 'е' && cb == 'ё') || (ca == 'ё' && cb == 'е')) {
        0.1
    } else if is_adjacent(ca, cb, lang) {
        0.65
    } else {
        1.5
    }
}

pub fn weighted_damerau(a_str: &str, b_str: &str, lang: Lang) -> f32 {
    if a_str == b_str {
        return 0.0;
    }
    let a: Vec<char> = a_str.chars().collect();
    let b: Vec<char> = b_str.chars().collect();
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > 2 {
        return 99.0;
    }
    let mut dp = vec![vec![0.0f32; lb + 1]; la + 1];
    for (i, row) in dp.iter_mut().enumerate().skip(1) {
        row[0] = i as f32;
    }
    for j in 1..=lb {
        dp[0][j] = j as f32;
    }
    for i in 1..=la {
        let ca = a[i - 1];
        for j in 1..=lb {
            let cb = b[j - 1];
            let sub_cost = sub_cost_fn(ca, cb, lang);
            let del_cost = if i > 1 && a[i - 1] == a[i - 2] { 0.7 } else { 1.0 };
            let ins_cost = if j > 1 && b[j - 1] == b[j - 2] { 0.7 } else { 0.95 };

            let mut best = (dp[i - 1][j] + del_cost)
                .min(dp[i][j - 1] + ins_cost)
                .min(dp[i - 1][j - 1] + sub_cost);
            if i > 1 && j > 1 && ca == b[j - 2] && a[i - 2] == cb {
                best = best.min(dp[i - 2][j - 2] + 0.55);
            }
            dp[i][j] = best;
        }
    }
    dp[la][lb]
}

/// Ультракомпактный индекс словаря на базе FST (минимальный конечный трансдьюсер).
/// В памяти держит только плоский байтовый буфер FST (~0.5–1 МБ на 120k слов вместо ~100 МБ HashMap).
pub struct SymSpellIndex {
    pub lang: Lang,
    pub max_dist: usize,
    /// Для совместимости с тестами, добавляющими слова по одному через `add_word`.
    pub words: HashMap<String, u64>,
    fst: Option<Fst<Vec<u8>>>,
    word_count: usize,
}

impl SymSpellIndex {
    pub fn new(lang: Lang, max_dist: usize) -> Self {
        Self {
            lang,
            max_dist,
            words: HashMap::new(),
            fst: None,
            word_count: 0,
        }
    }

    pub fn add_word(&mut self, word: &str, freq: u64) {
        let w = word.trim().to_lowercase();
        if w.chars().count() < 2 {
            return;
        }
        if let Some(&prev) = self.words.get(&w) {
            if freq <= prev {
                return;
            }
        }
        self.words.insert(w, freq.max(1));
        self.word_count = self.words.len();
    }

    pub fn len(&self) -> usize {
        self.word_count
    }

    pub fn is_empty(&self) -> bool {
        self.word_count == 0
    }

    pub fn load_file(&mut self, path: &Path, limit: usize) -> usize {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(_) => return 0,
        };
        let reader = BufReader::new(file);
        let mut loaded = 0usize;
        for line in reader.lines().map_while(Result::ok) {
            let mut it = line.split_whitespace();
            let Some(word) = it.next() else { continue };
            let freq = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(1);
            self.add_word(word, freq);
            loaded += 1;
            if loaded >= limit {
                break;
            }
        }
        loaded
    }

    /// Загружает словарь из запечённого `.fst` кэша (если он свежее исходных `.txt`),
    /// иначе собирает FST из `.txt`, сохраняет кэш и освобождает временную память.
    pub fn load_cached_fst(
        lang: Lang,
        sources: &[(&Path, usize)],
        cache_path: &Path,
    ) -> Self {
        let cache_fresh = fs::metadata(cache_path)
            .and_then(|m| m.modified())
            .ok()
            .map_or(false, |cm| {
                sources.iter().all(|(p, _)| {
                    if !p.exists() {
                        return true;
                    }
                    fs::metadata(p)
                        .and_then(|m| m.modified())
                        .map_or(false, |sm| cm >= sm)
                })
            });

        if cache_fresh {
            if let Ok(bytes) = fs::read(cache_path) {
                if let Ok(fst) = Fst::new(bytes) {
                    let count = fst.len();
                    return Self {
                        lang,
                        max_dist: 2,
                        words: HashMap::new(),
                        fst: Some(fst),
                        word_count: count,
                    };
                }
            }
        }

        // Собираем BTreeMap (отсортировано по UTF-8 байтам — требование FST)
        let mut map: BTreeMap<String, u64> = BTreeMap::new();
        for &(path, limit) in sources {
            let Ok(file) = File::open(path) else { continue };
            let reader = BufReader::new(file);
            let mut loaded = 0usize;
            for line in reader.lines().map_while(Result::ok) {
                let mut it = line.split_whitespace();
                let Some(raw_w) = it.next() else { continue };
                let w = raw_w.trim().to_lowercase();
                if w.chars().count() < 2 {
                    continue;
                }
                let freq = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(1).max(1);
                map.entry(w)
                    .and_modify(|e| {
                        if freq > *e {
                            *e = freq;
                        }
                    })
                    .or_insert(freq);
                loaded += 1;
                if loaded >= limit {
                    break;
                }
            }
        }

        let count = map.len();
        let mut build = MapBuilder::memory();
        for (k, v) in &map {
            let _ = build.insert(k.as_bytes(), *v);
        }
        drop(map); // сразу освобождаем временный BTreeMap

        let bytes = build.into_inner().unwrap_or_default();
        if count > 0 {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = cache_path.with_extension("fst.tmp");
            if fs::write(&tmp, &bytes).is_ok() {
                let _ = fs::remove_file(cache_path);
                let _ = fs::rename(&tmp, cache_path);
            }
        }
        let fst = if count > 0 { Fst::new(bytes).ok() } else { None };
        Self {
            lang,
            max_dist: 2,
            words: HashMap::new(),
            fst,
            word_count: count,
        }
    }

    #[inline]
    pub fn get_freq(&self, word: &str) -> u64 {
        let low = word.to_lowercase();
        if let Some(&f) = self.words.get(&low) {
            return f;
        }
        if let Some(ref fst) = self.fst {
            if let Some(out) = fst.get(low.as_bytes()) {
                return out.value();
            }
        }
        0
    }

    #[inline]
    pub fn contains(&self, word: &str) -> bool {
        self.get_freq(word) > 0
    }

    pub fn best_match(&self, word: &str) -> Option<(String, f32, u64)> {
        let w = word.to_lowercase();
        let exact_f = self.get_freq(&w);
        if exact_f > 0 {
            return Some((w, 0.0, exact_f));
        }
        let target: Vec<char> = w.chars().collect();
        let tlen = target.len();
        if tlen < 3 {
            return None;
        }
        let max_cost = if tlen <= 4 {
            MAX_COST_SHORT
        } else if tlen <= 6 {
            MAX_COST_MEDIUM
        } else {
            MAX_COST_LONG
        };

        let mut best: Option<(String, f32, u64)> = None;
        let mut best_score = f32::MAX;

        // 1. Поиск в FST методом ветвей и границ (100% точный взвешенный Дамерау–Левенштейн)
        if let Some(ref fst) = self.fst {
            // Храним строки DP по столбцам: target = a (введённое слово), candidate = b (путь в FST).
            // row[i] = weighted_damerau(target[..i], candidate[..depth])
            let mut init_row = vec![0.0f32; tlen + 1];
            for i in 1..=tlen {
                let del_c = if i > 1 && target[i - 1] == target[i - 2] { 0.7 } else { 1.0 };
                init_row[i] = init_row[i - 1] + del_c;
            }
            let mut ctx = FstSearchCtx {
                fst,
                target: &target,
                lang: self.lang,
                max_cost,
                max_depth: tlen + 2,
                best: None,
                best_score: f32::MAX,
                cur_word: String::with_capacity(32),
            };
            let root = fst.root();
            ctx.dfs(root, 0, None, None, &init_row);
            if ctx.best_score < best_score {
                best_score = ctx.best_score;
                best = ctx.best;
            }
        }

        // 2. Поиск в in-memory words (для тестов)
        for (cand, &freq) in &self.words {
            if cand.chars().count().abs_diff(tlen) > 2 {
                continue;
            }
            let cost = weighted_damerau(&w, cand, self.lang);
            if cost > max_cost {
                continue;
            }
            let score = cost - 0.035 * ((freq + 1) as f64).log10() as f32;
            if score < best_score {
                best_score = score;
                best = Some((cand.clone(), cost, freq));
            }
        }
        best
    }
}

struct FstSearchCtx<'a> {
    fst: &'a Fst<Vec<u8>>,
    target: &'a [char],
    lang: Lang,
    max_cost: f32,
    max_depth: usize,
    best: Option<(String, f32, u64)>,
    best_score: f32,
    cur_word: String,
}

impl<'a> FstSearchCtx<'a> {
    /// Перебирает все UTF-8 символы, исходящие из узла FST (1–4 байта), и вызывает `dfs`.
    fn for_each_char(&mut self, node: Node<'a>, out_acc: u64, prev_char: Option<char>, prev_prev_row: Option<&[f32]>, prev_row: &[f32]) {
        for tr in node.transitions() {
            let b0 = tr.inp;
            let o0 = out_acc.wrapping_add(tr.out.value());
            let n0 = self.fst.node(tr.addr);
            if b0 < 0x80 {
                self.step(n0, o0, b0 as char, prev_char, prev_prev_row, prev_row);
            } else if b0 & 0xE0 == 0xC0 {
                for tr1 in n0.transitions() {
                    let buf = [b0, tr1.inp];
                    if let Ok(s) = std::str::from_utf8(&buf) {
                        if let Some(ch) = s.chars().next() {
                            let o1 = o0.wrapping_add(tr1.out.value());
                            let n1 = self.fst.node(tr1.addr);
                            self.step(n1, o1, ch, prev_char, prev_prev_row, prev_row);
                        }
                    }
                }
            } else if b0 & 0xF0 == 0xE0 {
                for tr1 in n0.transitions() {
                    let n1 = self.fst.node(tr1.addr);
                    let o1 = o0.wrapping_add(tr1.out.value());
                    for tr2 in n1.transitions() {
                        let buf = [b0, tr1.inp, tr2.inp];
                        if let Ok(s) = std::str::from_utf8(&buf) {
                            if let Some(ch) = s.chars().next() {
                                let o2 = o1.wrapping_add(tr2.out.value());
                                let n2 = self.fst.node(tr2.addr);
                                self.step(n2, o2, ch, prev_char, prev_prev_row, prev_row);
                            }
                        }
                    }
                }
            }
        }
    }

    fn step(
        &mut self,
        node: Node<'a>,
        out_acc: u64,
        cb: char,
        prev_char: Option<char>,
        prev_prev_row: Option<&[f32]>,
        prev_row: &[f32],
    ) {
        let tlen = self.target.len();
        let ins_cost = if prev_char == Some(cb) { 0.7 } else { 0.95 };
        // Малый стек-буфер (слова до 60 символов)
        let mut stack_buf = [0.0f32; 64];
        let mut heap_buf: Vec<f32>;
        let cur: &mut [f32] = if tlen + 1 <= 64 {
            &mut stack_buf[..tlen + 1]
        } else {
            heap_buf = vec![0.0f32; tlen + 1];
            &mut heap_buf
        };

        cur[0] = prev_row[0] + ins_cost;
        let mut min_val = cur[0];

        for i in 1..=tlen {
            let ca = self.target[i - 1];
            let sc = sub_cost_fn(ca, cb, self.lang);
            let del_cost = if i > 1 && self.target[i - 1] == self.target[i - 2] { 0.7 } else { 1.0 };
            let mut v = (cur[i - 1] + del_cost)
                .min(prev_row[i] + ins_cost)
                .min(prev_row[i - 1] + sc);
            if i > 1 {
                if let (Some(pc), Some(ppr)) = (prev_char, prev_prev_row) {
                    if ca == pc && self.target[i - 2] == cb {
                        v = v.min(ppr[i - 2] + 0.55);
                    }
                }
            }
            cur[i] = v;
            if v < min_val {
                min_val = v;
            }
        }

        // Учитываем, что транспозиция может подтянуть значение с предыдущей строки (0.55 + prev_row_min)
        let prev_min = prev_row.iter().copied().fold(f32::MAX, f32::min);
        let lower_bound = min_val.min(prev_min + 0.55);
        // Динамическая отсечка: если даже с макс. бонусом за частоту (~0.25) лучше не станет — выходим!
        let limit = self.max_cost.min(self.best_score + 0.30);
        if lower_bound > limit {
            return;
        }

        let saved_len = self.cur_word.len();
        self.cur_word.push(cb);
        let depth = self.cur_word.chars().count();

        if node.is_final() {
            let cost = cur[tlen];
            if cost <= self.max_cost {
                let freq = out_acc.wrapping_add(node.final_output().value());
                let score = cost - 0.035 * ((freq + 1) as f64).log10() as f32;
                if score < self.best_score {
                    self.best_score = score;
                    self.best = Some((self.cur_word.clone(), cost, freq));
                }
            }
        }

        if depth < self.max_depth && node.len() > 0 {
            self.for_each_char(node, out_acc, Some(cb), Some(prev_row), cur);
        }
        self.cur_word.truncate(saved_len);
    }

    fn dfs(
        &mut self,
        node: Node<'a>,
        out_acc: u64,
        prev_char: Option<char>,
        prev_prev_row: Option<&[f32]>,
        prev_row: &[f32],
    ) {
        self.for_each_char(node, out_acc, prev_char, prev_prev_row, prev_row);
    }
}

pub struct SmartCorrector {
    pub ru: SymSpellIndex,
    pub en: SymSpellIndex,
}

impl SmartCorrector {
    pub fn new(ru: SymSpellIndex, en: SymSpellIndex) -> Self {
        Self { ru, en }
    }

    pub fn load_default(dict_dir: &Path) -> Self {
        let ru_txt = dict_dir.join("ru.txt");
        let ru_extra = dict_dir.join("ru_extra.txt");
        let ru_fst = dict_dir.join("ru.fst");
        let en_txt = dict_dir.join("en.txt");
        let en_fst = dict_dir.join("en.fst");

        let ru = SymSpellIndex::load_cached_fst(
            Lang::Ru,
            &[(&ru_txt, 120_000), (&ru_extra, 20_000)],
            &ru_fst,
        );
        let en = SymSpellIndex::load_cached_fst(Lang::En, &[(&en_txt, 50_000)], &en_fst);
        Self { ru, en }
    }

    pub fn try_split(&self, word: &str, lang: Lang) -> Option<String> {
        let low = word.to_lowercase();
        let chars: Vec<char> = low.chars().collect();
        let n = chars.len();
        if n < 5 {
            return None;
        }
        let idx = match lang {
            Lang::Ru => &self.ru,
            Lang::En => &self.en,
        };
        if idx.contains(&low) {
            return None;
        }
        let min_freq = match lang {
            Lang::Ru => 1_000u64,
            Lang::En => 10_000u64,
        };
        let mut best: Option<(String, u64)> = None;
        for i in 1..n {
            let left: String = chars[..i].iter().collect();
            let right: String = chars[i..].iter().collect();
            if right.chars().count() < 2 {
                continue;
            }
            if left.chars().count() == 1 {
                if lang != Lang::Ru || !RU_SPLIT_PREFIXES.contains(&left.as_str()) {
                    continue;
                }
            }
            let lf = if left.chars().count() == 1 && lang == Lang::Ru {
                100_000
            } else {
                idx.get_freq(&left)
            };
            let rf = idx.get_freq(&right);
            if lf >= min_freq && rf >= min_freq {
                let score = lf.min(rf);
                if best.as_ref().map_or(true, |(_, bs)| score > *bs) {
                    best = Some((format!("{left} {right}"), score));
                }
            }
        }
        best.map(|(s, _)| s)
    }

    pub fn try_join(&self, prev: &str, curr: &str) -> Option<String> {
        let pl = prev.to_lowercase();
        let cl = curr.to_lowercase();
        if pl.chars().count() < 2 || cl.chars().count() < 2 {
            return None;
        }
        let script = detect_script(&cl);
        if script != detect_script(&pl) {
            return None;
        }
        let idx = match script {
            Script::Ru => &self.ru,
            Script::En => &self.en,
            _ => return None,
        };
        if idx.contains(&cl) {
            return None;
        }
        let joined = format!("{pl}{cl}");
        if idx.contains(&joined) {
            return Some(preserve_case(prev, &joined));
        }
        if let Some((cand, cost, _freq)) = idx.best_match(&joined) {
            if cost <= 0.95 {
                return Some(preserve_case(prev, &cand));
            }
        }
        None
    }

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
        let char_len = word.chars().count();
        if char_len == 0 {
            return None;
        }
        let low = word.to_lowercase();
        if user_words.contains(&low) {
            return None;
        }
        if word.chars().any(|c| c.is_ascii_digit() || matches!(c, '_' | '/' | '@' | '\\')) {
            return None;
        }

        // Контекстная раскладка для коротких 1–2 буквенных слов
        if layout_switch && char_len < min_len {
            if let Some(pl) = prev_lang {
                let script = detect_script(word);
                if pl == Lang::Ru && script == Script::En {
                    if !EN_SHORT_KEEP.contains(&low.as_str()) {
                        let switched = switch_layout(&low, Lang::Ru);
                        if RU_SHORT_LAYOUT.contains(&switched.as_str()) {
                            return Some(Correction {
                                original: word.to_string(),
                                corrected: preserve_case(word, &switched),
                                kind: CorrectionKind::Layout,
                            });
                        }
                    }
                } else if pl == Lang::En && script == Script::Ru {
                    if !RU_SHORT_LAYOUT.contains(&low.as_str()) {
                        let switched = switch_layout(&low, Lang::En);
                        if switched.chars().all(|c| c.is_ascii_alphabetic())
                            && (switched == "i" || switched == "a" || EN_SHORT_KEEP.contains(&switched.as_str()))
                        {
                            return Some(Correction {
                                original: word.to_string(),
                                corrected: preserve_case(word, &switched),
                                kind: CorrectionKind::Layout,
                            });
                        }
                    }
                }
            }
            return None;
        }

        let all_upper = char_len >= 2
            && word.chars().any(|c| c.is_alphabetic())
            && word.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
        if all_upper {
            return None;
        }

        if layout_switch && word.chars().any(is_extra_layout_char) {
            let alt_ru = switch_layout(&low, Lang::Ru);
            if alt_ru.chars().all(|c| c.is_alphabetic()) && self.ru.contains(&alt_ru) {
                return Some(Correction {
                    original: word.to_string(),
                    corrected: preserve_case(word, &alt_ru),
                    kind: CorrectionKind::Layout,
                });
            }
        }

        if word.chars().any(|c| !c.is_alphabetic()) {
            return None;
        }

        let script = detect_script(word);
        let (primary, secondary, other_lang) = match script {
            Script::Ru => (&self.ru, &self.en, Lang::En),
            Script::En => (&self.en, &self.ru, Lang::Ru),
            _ => return None,
        };

        if primary.contains(&low) {
            return None;
        }

        if layout_switch {
            let switched = switch_layout(&low, other_lang);
            if switched.chars().all(|c| c.is_alphabetic()) && secondary.contains(&switched) {
                return Some(Correction {
                    original: word.to_string(),
                    corrected: preserve_case(word, &switched),
                    kind: CorrectionKind::Layout,
                });
            }
        }

        if autocorrect {
            let lang = match script {
                Script::Ru => Lang::Ru,
                _ => Lang::En,
            };
            if let Some((cand, cost, _freq)) = primary.best_match(&low) {
                if cand != low {
                    if cost >= 0.95 {
                        if let Some(split) = self.try_split(&low, lang) {
                            return Some(Correction {
                                original: word.to_string(),
                                corrected: preserve_case(word, &split),
                                kind: CorrectionKind::Split,
                            });
                        }
                    }
                    return Some(Correction {
                        original: word.to_string(),
                        corrected: preserve_case(word, &cand),
                        kind: CorrectionKind::Typo,
                    });
                }
            } else if let Some(split) = self.try_split(&low, lang) {
                return Some(Correction {
                    original: word.to_string(),
                    corrected: preserve_case(word, &split),
                    kind: CorrectionKind::Split,
                });
            }
        }
        None
    }
}
