//! Словарь: минимальный конечный автомат (FST), на рёбрах которого лежит цена слова.
//!
//! Цена слова `−ln P(c)` раскладывается по рёбрам так, что сумма от корня до любого
//! узла равна цене самого частого слова под ним (полукольцо min-plus). Поэтому в
//! каждом узле известна точная нижняя граница: «дешевле в этой ветке ничего нет».
//! Вместе с нижней границей по опечаткам это даёт честный метод ветвей и границ —
//! поиск по трём миллионам форм быстрее, чем раньше по 120 тысячам.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

use fst::raw::{Fst, Node};
use fst::MapBuilder;

use crate::keyboard_geo::Lang;
use crate::model::{encode, Channel, CharLm, Params, Row, MAX_WORD};

const MAGIC: &[u8; 4] = b"SKD3";
/// Шаг квантования цены: 1/8 ната (13 % вероятности). Грубее — автомат меньше.
const COST_SCALE: f32 = 8.0;
/// Потолок работы на один поиск. Перехватчик клавиатуры обязан отвечать быстро: если
/// за столько шагов ясности нет, слово остаётся как есть.
const MAX_STEPS: u32 = 60_000;

/// Насколько тяжёлый промах ещё имеет смысл искать: в коротком слове это одна ошибка,
/// в длинном — две-три. Дальше начинаются совпадения.
fn reach(len: usize) -> f32 {
    match len {
        0..=2 => 7.5,
        3..=4 => 11.5,
        5..=6 => 15.0,
        7..=9 => 18.0,
        _ => 21.0,
    }
}

/// Слово словаря, на которое похоже набранное.
#[derive(Debug, Clone)]
pub struct Hit {
    pub word: Vec<u8>,
    /// Полная цена: частота слова + промах.
    pub cost: f32,
    /// Только промах: −ln P(набрано | надо).
    pub channel: f32,
}

pub struct Lexicon {
    pub lang: Lang,
    pub channel: Channel,
    fst: Option<Fst<Vec<u8>>>,
    lm: CharLm,
    ln_total: f32,
    fst_words: usize,
    /// Слова, добавленные по одному: личные и тестовые.
    extra: HashMap<Vec<u8>, u64>,
    extra_total: u64,
}

#[inline]
fn pack(cost: f32) -> u64 {
    (cost.max(0.0) * COST_SCALE).round() as u64
}

#[inline]
fn unpack(v: u64) -> f32 {
    v as f32 / COST_SCALE
}

impl Lexicon {
    /// Пустой словарь; слова добавляются через `add_word`.
    pub fn new(lang: Lang, params: Params) -> Self {
        Self {
            lang,
            channel: Channel::new(lang, params),
            fst: None,
            lm: CharLm::uniform(lang),
            ln_total: 0.0,
            fst_words: 0,
            extra: HashMap::new(),
            extra_total: 0,
        }
    }

    /// Личное слово или сочетание («хотя бы») с частотой `freq` — в тех же единицах,
    /// что и у всего словаря.
    pub fn add_word(&mut self, word: &str, freq: u64) {
        let Some(w) = encode(word.trim(), self.lang) else { return };
        if w.is_empty() || w.len() > MAX_WORD {
            return;
        }
        let freq = freq.max(1);
        let old = self.extra.get(&w).copied().unwrap_or(0);
        if freq > old {
            self.extra_total += freq - old;
            self.extra.insert(w, freq);
        }
    }

    /// Частота слова, добавленного через `add_word`.
    pub fn extra_freq(&self, word: &str) -> Option<u64> {
        self.extra.get(&encode(word.trim(), self.lang)?).copied()
    }

    /// Возвращает добавленному слову прежнюю частоту; `None` — убирает его.
    pub fn restore_word(&mut self, word: &str, freq: Option<u64>) {
        let Some(w) = encode(word.trim(), self.lang) else { return };
        let old = match freq {
            Some(f) => self.extra.insert(w, f),
            None => self.extra.remove(&w),
        };
        self.extra_total = self.extra_total - old.unwrap_or(0) + freq.unwrap_or(0);
    }

    pub fn len(&self) -> usize {
        self.fst_words + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn lm(&self) -> &CharLm {
        &self.lm
    }

    pub fn ln_total(&self) -> f32 {
        if self.fst.is_some() {
            self.ln_total
        } else {
            (self.extra_total.max(1) as f32).ln()
        }
    }

    #[inline]
    fn extra_cost(&self, freq: u64) -> f32 {
        (self.ln_total() - (freq as f32).ln()).max(0.0)
    }

    /// Цена слова `−ln P(c)`. `None` — слова нет.
    pub fn lookup(&self, w: &[u8]) -> Option<f32> {
        if let Some(&f) = self.extra.get(w) {
            return Some(self.extra_cost(f));
        }
        let fst = self.fst.as_ref()?;
        let mut key = [0u8; MAX_WORD];
        let key = key.get_mut(..w.len())?;
        key.iter_mut().zip(w).for_each(|(k, b)| *k = b + 1);
        Some(unpack(fst.get(&*key)?.value()))
    }

    pub fn contains(&self, word: &str) -> bool {
        encode(word, self.lang).map_or(false, |w| self.lookup(&w).is_some())
    }

    /// Если есть слово, у которого «частота + промах» не дороже `limit`, — возвращает его
    /// и всех, кто хуже него не больше чем на `margin`, от лучшего к худшему.
    /// Само набранное слово в ответ не входит.
    pub fn search(&self, typed: &[u8], limit: f32, margin: f32) -> Vec<Hit> {
        if typed.is_empty() || typed.len() > MAX_WORD || limit <= 0.0 {
            return Vec::new();
        }
        let extra = self.channel.extra_costs(typed);
        // Сначала только лучший: граница сжимается быстрее всего, а для верных слов поиск
        // на этом и кончается. Соперников ищем вторым проходом, уже зная границу.
        let best = self.pass(typed, &extra, limit, 0.0);
        match best.first() {
            Some(b) if margin > 0.0 => self.pass(typed, &extra, b.cost + margin, margin),
            _ => best,
        }
    }

    fn pass(&self, typed: &[u8], extra: &[f32], limit: f32, margin: f32) -> Vec<Hit> {
        let mut s = Search {
            lex: self,
            typed,
            extra,
            margin,
            bound: limit,
            reach: reach(typed.len()),
            steps: 0,
            path: Vec::with_capacity(MAX_WORD),
            hits: Vec::new(),
            swap_min: self.channel.p.swap_alt.min(self.channel.p.swap_same),
        };
        for (w, &f) in &self.extra {
            if w.len().abs_diff(typed.len()) > 2 || w.as_slice() == typed {
                continue;
            }
            let channel = self.channel.cost(typed, w);
            s.offer(w, self.extra_cost(f) + channel, channel);
        }
        if let Some(fst) = &self.fst {
            let start = Row::start(extra);
            s.walk(fst, fst.root(), 0, None, &start, &start);
        }
        if s.steps >= MAX_STEPS {
            return Vec::new();
        }
        let bound = s.bound;
        let mut hits = s.hits;
        hits.retain(|h| h.cost <= bound);
        hits.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        hits
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let fst = self.fst.as_ref().map(|f| f.as_bytes()).unwrap_or(&[]);
        let lm = self.lm.as_bytes();
        let mut out = Vec::with_capacity(24 + lm.len() + fst.len());
        out.extend_from_slice(MAGIC);
        out.push(match self.lang {
            Lang::Ru => b'r',
            Lang::En => b'e',
        });
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&self.ln_total.to_le_bytes());
        out.extend_from_slice(&(self.fst_words as u32).to_le_bytes());
        out.extend_from_slice(&(lm.len() as u32).to_le_bytes());
        out.extend_from_slice(lm);
        out.extend_from_slice(fst);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, &out)?;
        fs::rename(&tmp, path)
    }

    pub fn load(lang: Lang, path: &Path, params: Params) -> io::Result<Self> {
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
        let mut data = fs::read(path)?;
        let tag = match lang {
            Lang::Ru => b'r',
            Lang::En => b'e',
        };
        if data.len() < 20 || &data[..4] != MAGIC || data[4] != tag {
            return Err(bad("не похоже на словарь SmartKeys"));
        }
        let word = |i: usize| [data[i], data[i + 1], data[i + 2], data[i + 3]];
        let ln_total = f32::from_le_bytes(word(8));
        let fst_words = u32::from_le_bytes(word(12)) as usize;
        let lm_len = u32::from_le_bytes(word(16)) as usize;
        if data.len() < 20 + lm_len {
            return Err(bad("словарь обрезан"));
        }
        let lm = CharLm::from_bytes(lang, &data[20..20 + lm_len])
            .ok_or_else(|| bad("буквенная модель другого размера"))?;
        let fst_bytes = data.split_off(20 + lm_len);
        let fst = Fst::new(fst_bytes).map_err(|_| bad("автомат повреждён"))?;
        let mut lex = Self::new(lang, params);
        lex.fst = Some(fst);
        lex.lm = lm;
        lex.ln_total = ln_total;
        lex.fst_words = fst_words;
        Ok(lex)
    }
}

struct Search<'a> {
    lex: &'a Lexicon,
    typed: &'a [u8],
    extra: &'a [f32],
    margin: f32,
    /// Дороже этого уже не интересно.
    bound: f32,
    /// Предел для самого промаха, без частоты слова.
    reach: f32,
    steps: u32,
    path: Vec<u8>,
    hits: Vec<Hit>,
    swap_min: f32,
}

impl<'a> Search<'a> {
    #[inline]
    fn offer(&mut self, word: &[u8], cost: f32, channel: f32) {
        if cost > self.bound || channel > self.reach {
            return;
        }
        self.bound = self.bound.min(cost + self.margin);
        self.hits.push(Hit { word: word.to_vec(), cost, channel });
    }

    fn walk(
        &mut self,
        fst: &'a Fst<Vec<u8>>,
        node: Node<'a>,
        acc: u64,
        prev: Option<u8>,
        prev_row: &Row,
        row: &Row,
    ) {
        if self.path.len() >= self.typed.len() + 3 || self.path.len() >= MAX_WORD {
            return;
        }
        // Сначала ветка «набрано верно»: она быстрее всего находит хороший ответ,
        // а он сжимает границу для всех остальных.
        let expected = self.typed.get(self.path.len()).map(|b| b + 1);
        let first = expected.and_then(|b| node.find_input(b));
        if let Some(i) = first {
            self.step(fst, node, i, acc, prev, prev_row, row);
        }
        for i in 0..node.len() {
            if Some(i) != first {
                self.step(fst, node, i, acc, prev, prev_row, row);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        fst: &'a Fst<Vec<u8>>,
        node: Node<'a>,
        i: usize,
        acc: u64,
        prev: Option<u8>,
        prev_row: &Row,
        row: &Row,
    ) {
        let tr = node.transition(i);
        let acc = acc + tr.out.value();
        let prior = unpack(acc);
        // Строка не может стать дешевле минимума предыдущей: дешёвая проверка до расчёта.
        if prior + row.min.min(prev_row.min + self.swap_min) > self.bound || self.steps >= MAX_STEPS {
            return;
        }
        self.steps += 1;
        let ch = tr.inp - 1;
        let next = self
            .lex
            .channel
            .next_row(self.typed, self.extra, prev_row, row, prev, ch, self.path.len());
        let floor = next.min.min(row.min + self.swap_min);
        if floor > self.reach || prior + floor > self.bound {
            return;
        }
        let child = fst.node(tr.addr);
        self.path.push(ch);
        if child.is_final() {
            let channel = next.v[self.typed.len()];
            if channel.is_finite() && channel > 0.0 {
                let v = acc + child.final_output().value();
                let cost = unpack(v) + channel;
                if cost <= self.bound {
                    let word = std::mem::take(&mut self.path);
                    // Личная запись того же слова важнее словарной.
                    if !self.lex.extra.contains_key(&word) {
                        self.offer(&word, cost, channel);
                    }
                    self.path = word;
                }
            }
        }
        self.walk(fst, child, acc, Some(ch), row, &next);
        self.path.pop();
    }
}

/// Сборка словаря из списков слов.
pub struct Builder {
    lang: Lang,
    total: f64,
    words: BTreeMap<Vec<u8>, f32>,
}

impl Builder {
    /// `total` — сколько всего словоупотреблений в корпусе, откуда взяты частоты.
    pub fn new(lang: Lang, total: f64) -> Self {
        Self { lang, total: total.max(1.0), words: BTreeMap::new() }
    }

    pub fn insert(&mut self, w: &[u8], freq: f64) {
        if w.is_empty() || w.len() > MAX_WORD {
            return;
        }
        let cost = (self.total / freq.max(1e-3)).ln().max(0.0) as f32;
        let slot = self.words.entry(w.to_vec()).or_insert(cost);
        *slot = slot.min(cost);
    }

    pub fn contains(&self, w: &[u8]) -> bool {
        self.words.contains_key(w)
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn build(&self, params: Params) -> Lexicon {
        // Буквенная модель учится на разных словах, а не на тексте: ей нужно узнавать
        // незнакомые слова, а не помнить «что» и «не». Частые слова весят чуть больше.
        let ln_total = self.total.ln() as f32;
        let space = encode(" ", self.lang).unwrap_or_default();
        let lm = CharLm::train(
            self.lang,
            self.words
                .iter()
                .filter(|(w, _)| !w.contains(&space[0]))
                .map(|(w, cost)| (w.as_slice(), 0.3 + (ln_total - cost).max(0.0))),
        );
        let mut map = MapBuilder::memory();
        let mut key = Vec::with_capacity(MAX_WORD);
        for (w, cost) in &self.words {
            key.clear();
            key.extend(w.iter().map(|b| b + 1));
            map.insert(&key, pack(*cost)).expect("ключи BTreeMap идут по порядку");
        }
        let bytes = map.into_inner().expect("запись в память не отказывает");
        let mut lex = Lexicon::new(self.lang, params);
        lex.fst = Fst::new(bytes).ok();
        lex.lm = lm;
        lex.ln_total = ln_total;
        lex.fst_words = self.words.len();
        lex
    }
}
