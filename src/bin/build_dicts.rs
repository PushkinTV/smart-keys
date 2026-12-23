//! Сборка словарей `ru.skd` и `en.skd` из открытых источников.
//!
//! ```text
//! python scripts/fetch_dicts.py            # скачать сырьё в dictionaries/raw
//! cargo run --release --bin build_dicts    # собрать
//! ```
//!
//! Сырьё: частоты по субтитрам (FrequencyWords), все формы слов OpenCorpora,
//! английский словарь Hunspell, термины программистов (cspell), предложения Tatoeba
//! (частые сочетания слов).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Instant;

use smart_keys::keyboard_geo::Lang;
use smart_keys::lexicon::{Builder, Lexicon};
use smart_keys::model::{decode, encode, Params};

/// Частота, которую приписываем слову словаря, ни разу не встреченному в субтитрах.
const UNSEEN: f64 = 0.7;
/// То же для английского технического термина: редкое, но настоящее слово.
const TERM: f64 = 400.0;

fn read_counts(path: &Path, lang: Lang) -> (HashMap<Vec<u8>, f64>, f64) {
    let mut map: HashMap<Vec<u8>, f64> = HashMap::new();
    let mut total = 0.0;
    let file = fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line);
        let mut it = line.split_whitespace();
        let (Some(word), Some(freq)) = (it.next(), it.next().and_then(|f| f.parse::<f64>().ok())) else {
            continue;
        };
        total += freq;
        if word.starts_with(['-', '\'']) || word.ends_with(['-', '\'']) {
            continue;
        }
        if let Some(w) = encode(word, lang) {
            *map.entry(w).or_insert(0.0) += freq;
        }
    }
    (map, total)
}

fn read_words(path: &Path, lang: Lang) -> HashSet<Vec<u8>> {
    let file = fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| encode(l.trim(), lang))
        .collect()
}

/// Слово из субтитров, которого нет в проверенном словаре: новое слово или чья-то
/// опечатка? Если его частоту целиком объясняют промахи в частом соседе — опечатка.
fn is_noise(base: &Lexicon, w: &[u8], freq: f64) -> bool {
    let ln_total = f64::from(base.ln_total());
    let own = (ln_total - freq.ln()) as f32;
    base.search(w, own + 6.0, 8.0).iter().any(|h| {
        // Ошибка правописания держится стойко: до 30 % употреблений слова.
        // Случайный промах — редкость, его вероятность и есть цена канала.
        let neighbour = ln_total - f64::from(h.cost - h.channel);
        let slip = f64::from(h.channel);
        let habitual = h.channel <= 7.6 && w.len() >= 5;
        let expected = neighbour - slip + 1.6;
        freq.ln() < expected || (habitual && freq.ln() < neighbour - 1.2)
    })
}

fn keep_real(base: &Lexicon, cand: Vec<(Vec<u8>, f64)>) -> (Vec<(Vec<u8>, f64)>, Vec<(Vec<u8>, f64)>) {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = cand.len().div_ceil(threads).max(1);
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    std::thread::scope(|s| {
        let jobs: Vec<_> = cand
            .chunks(chunk)
            .map(|part| s.spawn(move || part.iter().map(|(w, f)| is_noise(base, w, *f)).collect::<Vec<_>>()))
            .collect();
        for (part, job) in cand.chunks(chunk).zip(jobs) {
            for (item, noise) in part.iter().zip(job.join().unwrap()) {
                if noise { bad.push(item.clone()) } else { good.push(item.clone()) }
            }
        }
    });
    (good, bad)
}

/// Все формы слова по классу из `ru_extra.txt`.
fn inflect(word: &str, class: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let cut = |n: usize| -> String { chars[..chars.len().saturating_sub(n)].iter().collect() };
    let add = |stem: &str, ends: &str| -> Vec<String> {
        ends.split(' ').map(|e| format!("{stem}{}", if e == "_" { "" } else { e })).collect()
    };
    let last = |s: &str| s.chars().last().unwrap_or(' ');
    let hiss = |c: char| "жшчщ".contains(c);
    let vowel = |c: char| "аеёиоуыэюя".contains(c);
    match class {
        "м" => {
            let mut out = match last(word) {
                'й' => add(&cut(1), "й я ю ем е и ев ям ями ях"),
                'ь' => add(&cut(1), "ь я ю ем ём е и ей ям ями ях"),
                'г' | 'к' | 'х' => add(word, "_ а у ом е и ов ам ами ах"),
                'ц' => add(word, "_ а у ом ем е ы ов ев ам ами ах"),
                c if hiss(c) => add(word, "_ а у ом ем е и ей ам ами ах"),
                _ => add(word, "_ а у ом е ы ов ам ами ах"),
            };
            // «уёбок» → «уёбка»: беглая гласная.
            if chars.len() > 4 && ["ок", "ек", "ёк"].iter().any(|e| word.ends_with(e)) {
                out.extend(add(&cut(2), "ка ку ком ке ки ков кам ками ках"));
            }
            out
        }
        "ж" => match last(word) {
            'ь' => add(&cut(1), "ь и ью ей ям ями ях"),
            'я' if word.ends_with("ия") => add(&cut(1), "я и ю ей й ям ями ях"),
            'я' => add(&cut(1), "я и е ю ей ёй ям ями ях"),
            'а' => {
                let stem = cut(1);
                match last(&stem) {
                    'к' => {
                        let mut out = add(&stem, "а и е у ой ою ам ами ах");
                        let before = chars[chars.len().saturating_sub(3)];
                        let root = cut(2);
                        out.push(if vowel(before) {
                            stem
                        } else if hiss(before) || before == 'ц' {
                            format!("{root}ек")
                        } else if before == 'й' || before == 'ь' {
                            format!("{}ек", cut(3))
                        } else {
                            format!("{root}ок")
                        });
                        out
                    }
                    'г' | 'х' => add(&stem, "а и е у ой ою ам ами ах _"),
                    c if hiss(c) => add(&stem, "а и е у ей ой ам ами ах _"),
                    'ц' => add(&stem, "а ы е у ей ам ами ах _"),
                    _ => add(&stem, "а ы е у ой ою ам ами ах _"),
                }
            }
            _ => vec![word.to_string()],
        },
        "п" => {
            let stem = cut(2);
            let c = last(&stem);
            let mut out = if hiss(c) || "гкх".contains(c) {
                add(&stem, "ий ая ое ие ого ому им ом ой ую их ими о")
            } else {
                add(&stem, "ый ая ое ые ого ому ым ом ой ую ых ыми о")
            };
            out.push(word.to_string());
            out
        }
        "и" => {
            let stem = cut(3);
            // Чередование в «я»-форме и причастии: фикшу, запощу, коммичу, стримлю.
            let swap = |n: usize, c: &str| format!("{}{c}", cut(3 + n));
            let soft = match last(&stem) {
                'б' | 'п' | 'в' | 'ф' | 'м' => format!("{stem}л"),
                'т' if stem.ends_with("ст") => swap(2, "щ"),
                'с' => swap(1, "ш"),
                'з' | 'д' => swap(1, "ж"),
                'т' => swap(1, "ч"),
                _ => stem.clone(),
            };
            let c = last(&stem);
            let mut out = add(&stem, "ить ишь ит им ите ил ила ило или ив ивший ившая");
            out.push(format!("{soft}{}", if hiss(last(&soft)) { "у" } else { "ю" }));
            out.extend(add(&stem, if hiss(c) { "ат а и ите" } else { "ят я" }));
            out.extend(add(&stem, if vowel(c) { "й йте" } else { "ь ьте и ите" }));
            out.extend(add(&soft, "ен ена ено ены енный енная енное енные енного енную енных енным ение ения"));
            out
        }
        "а" => add(&cut(2), "ть ю ешь ет ем ете ют л ла ло ли й йте я в н на но ны нный нная нное нные нного нную нных нным"),
        "н" => add(&cut(3), "уть у ешь ет ем ете ут ул ула уло ули и ите ь ьте ув ута уто уты утый утая утое утые"),
        "ис" | "ас" | "нс" => {
            let base: String = cut(2);
            inflect(&base, &class.chars().take(1).collect::<String>())
                .into_iter()
                .filter(|f| !f.ends_with("ый") && !f.ends_with("ая") && !f.ends_with("ое"))
                .map(|f| if vowel(last(&f)) { format!("{f}сь") } else { format!("{f}ся") })
                .collect()
        }
        _ => vec![word.to_string()],
    }
}

/// Строки без комментариев.
fn lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

fn extra_words(path: &Path, lang: Lang) -> Vec<(Vec<u8>, f64)> {
    let (mut class, mut freq) = ("=".to_string(), 500.0);
    let mut out = Vec::new();
    for line in lines(path) {
        if let Some((head, _)) = line.strip_prefix('[').and_then(|l| l.split_once(']')) {
            let mut it = head.split_whitespace();
            class = it.next().unwrap_or("=").to_string();
            freq = it.next().and_then(|f| f.parse().ok()).unwrap_or(500.0);
            continue;
        }
        for item in line.split_whitespace() {
            let (prefixes, word) = item.split_once('|').unwrap_or(("", item));
            for prefix in std::iter::once("").chain(prefixes.split(',').filter(|p| !p.is_empty())) {
                let forms = inflect(&format!("{prefix}{word}"), &class);
                // Частота делится между формами неравномерно: первая — основная.
                for (i, f) in forms.iter().enumerate() {
                    if let Some(w) = encode(f, lang) {
                        out.push((w, if i == 0 || class == "=" { freq } else { freq * 0.3 }));
                    }
                }
            }
        }
    }
    out
}

fn wrong_words(path: &Path) -> HashSet<Vec<u8>> {
    lines(path).iter().flat_map(|l| l.split_whitespace()).filter_map(|w| encode(w.split('=').next()?, Lang::Ru)).collect()
}

/// «хочеться», «ооочень»: по самой форме видно, что это не новое слово.
fn malformed(w: &[u8], forms: &HashSet<Vec<u8>>) -> bool {
    if w.windows(3).any(|t| t[0] == t[1] && t[1] == t[2]) {
        return true;
    }
    let text = decode(w, Lang::Ru);
    let twin = if let Some(stem) = text.strip_suffix("ться") {
        format!("{stem}тся")
    } else if let Some(stem) = text.strip_suffix("тся") {
        format!("{stem}ться")
    } else {
        return false;
    };
    encode(&twin, Lang::Ru).is_some_and(|t| forms.contains(&t))
}

/// Частые пары соседних слов из предложений: «не знаю», «в общем», «потому что».
fn phrases(path: &Path, lang: Lang) -> (HashMap<Vec<u8>, f64>, f64) {
    let mut pairs: HashMap<Vec<u8>, f64> = HashMap::new();
    let mut total = 0.0;
    let Ok(file) = fs::File::open(path) else { return (pairs, 1.0) };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let text = line.rsplit('\t').next().unwrap_or("").to_string();
        let mut prev: Option<&str> = None;
        for raw in text.split(' ') {
            let word = raw.trim_matches(|c: char| !c.is_alphabetic());
            total += 1.0;
            let clean_left = raw.starts_with(word);
            if let (Some(p), true, false) = (prev, clean_left, word.is_empty()) {
                if let Some(key) = encode(&format!("{p} {word}"), lang) {
                    *pairs.entry(key).or_insert(0.0) += 1.0;
                }
            }
            prev = (raw.ends_with(word) && !word.is_empty()).then_some(word);
        }
    }
    (pairs, total)
}

/// Разворачивает словарь Hunspell (.dic + .aff) в список форм.
fn hunspell(dic: &Path, aff: &Path) -> HashSet<Vec<u8>> {
    struct Rule { flag: char, prefix: bool, cross: bool, strip: String, add: String, cond: Vec<(bool, Vec<char>)> }
    let parse_cond = |c: &str| -> Vec<(bool, Vec<char>)> {
        let mut out = Vec::new();
        let mut it = c.chars();
        while let Some(ch) = it.next() {
            if ch == '[' {
                let set: Vec<char> = it.by_ref().take_while(|c| *c != ']').collect();
                let neg = set.first() == Some(&'^');
                out.push((neg, if neg { set[1..].to_vec() } else { set }));
            } else if ch == '.' {
                out.push((true, Vec::new()));
            } else {
                out.push((false, vec![ch]));
            }
        }
        out
    };
    let mut rules: Vec<Rule> = Vec::new();
    let mut cross: HashMap<char, bool> = HashMap::new();
    for line in fs::read_to_string(aff).unwrap_or_default().lines() {
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() >= 4 && (p[0] == "PFX" || p[0] == "SFX") {
            let flag = p[1].chars().next().unwrap();
            if p.len() == 4 && (p[2] == "Y" || p[2] == "N") {
                cross.insert(flag, p[2] == "Y");
            } else if p.len() >= 5 {
                let zero = |s: &str| if s == "0" { String::new() } else { s.split('/').next().unwrap().to_string() };
                rules.push(Rule { flag, prefix: p[0] == "PFX", cross: *cross.get(&flag).unwrap_or(&true), strip: zero(p[2]), add: zero(p[3]), cond: parse_cond(p[4]) });
            }
        }
    }
    let fits = |w: &str, r: &Rule| -> bool {
        let ch: Vec<char> = w.chars().collect();
        if ch.len() < r.cond.len() || ch.len() <= r.strip.chars().count() { return false; }
        let part = if r.prefix { &ch[..r.cond.len()] } else { &ch[ch.len() - r.cond.len()..] };
        let edge = if r.prefix { w.starts_with(&r.strip) } else { w.ends_with(&r.strip) };
        edge && part.iter().zip(&r.cond).all(|(c, (neg, set))| set.contains(c) != *neg)
    };
    let apply = |w: &str, r: &Rule| -> String {
        if r.prefix { format!("{}{}", r.add, &w[r.strip.len()..]) } else { format!("{}{}", &w[..w.len() - r.strip.len()], r.add) }
    };
    let mut out = HashSet::new();
    for line in fs::read_to_string(dic).unwrap_or_default().lines().skip(1) {
        let (stem, flags) = line.split_once('/').unwrap_or((line, ""));
        let mut forms = vec![stem.to_string()];
        let mine: Vec<&Rule> = rules.iter().filter(|r| flags.contains(r.flag)).collect();
        for r in mine.iter().filter(|r| !r.prefix && fits(stem, r)) {
            forms.push(apply(stem, r));
        }
        let suffixed = forms.clone();
        for r in mine.iter().filter(|r| r.prefix) {
            for f in suffixed.iter().take(if r.cross { usize::MAX } else { 1 }) {
                if fits(f, r) { forms.push(apply(f, r)); }
            }
        }
        out.extend(forms.iter().filter_map(|f| encode(f, Lang::En)));
    }
    out
}

/// Разные слова, а не написания одного: частота у каждого своя.
const BRITISH_PAIRS: &str = "gray=grey program=programme programs=programmes check=cheque checks=cheques \
    tire=tyre tires=tyres plow=plough skeptical=sceptical aging=ageing judgment=judgement \
    aluminum=aluminium jewelry=jewellery mustache=moustache pajamas=pyjamas fulfill=fulfil \
    enroll=enrol practice=practise practiced=practised practicing=practising math=maths mom=mum \
    airplane=aeroplane airplanes=aeroplanes maneuver=manoeuvre story=storey ton=tonne tons=tonnes \
    learned=learnt spelled=spelt while=whilst among=amongst artifact=artefact artifacts=artefacts";

/// Британские написания американского слова: в Hunspell только американские.
/// `forms` нужен, чтобы отличить «travel» + «ed» от «pull» + «ed».
fn british(word: &str, forms: &HashSet<Vec<u8>>) -> Vec<String> {
    /// (основы, сколько букв отрезать, что приписать, какие хвосты бывают и какими становятся)
    type Family = (&'static str, usize, &'static str, &'static [(&'static str, &'static str)]);
    const FAMILIES: &[Family] = &[
        (
            "color favor behavior honor labor neighbor humor flavor harbor rumor vapor armor endeavor \
             savor vigor odor tumor parlor candor rigor valor splendor glamor",
            2,
            "our",
            &[
                ("", ""), ("s", "s"), ("ed", "ed"), ("ing", "ing"), ("er", "er"), ("ers", "ers"), ("y", "y"),
                ("ly", "ly"), ("ful", "ful"), ("fully", "fully"), ("less", "less"), ("able", "able"),
                ("ably", "ably"), ("ite", "ite"), ("ites", "ites"), ("al", "al"), ("ally", "ally"), ("hood", "hood"),
                ("hoods", "hoods"),
            ],
        ),
        (
            "center theater meter liter fiber caliber luster somber specter kilometer centimeter millimeter epicenter",
            2,
            "r",
            &[("", "e"), ("s", "es"), ("ed", "ed"), ("ing", "ing")],
        ),
        ("catalog dialog analog monolog prolog epilog", 0, "u", &[("", "e"), ("s", "es"), ("ed", "ed"), ("ing", "ing")]),
        ("defense offense license pretense", 2, "ce", &[("", ""), ("s", "s"), ("less", "less")]),
    ];
    let mut out = Vec::new();
    for (stems, cut, middle, tails) in FAMILIES {
        for stem in stems.split_whitespace() {
            let Some(tail) = word.strip_prefix(stem) else { continue };
            if let Some((_, gb)) = tails.iter().find(|(us, _)| *us == tail) {
                out.push(format!("{}{middle}{gb}", &stem[..stem.len() - cut]));
            }
        }
    }
    // «realize» → «realise», «analyze» → «analyse».
    for (us, gb) in [("iz", "is"), ("yz", "ys")] {
        let Some(at) = word.rfind(us).filter(|at| *at >= 3) else { continue };
        let (stem, tail) = (&word[..at], &word[at + 2..]);
        let ending = ["e", "es", "ed", "ing", "er", "ers", "ation", "ations", "ational", "able"].contains(&tail);
        if ending && !stem.ends_with('s') {
            out.push(format!("{stem}{gb}{tail}"));
        }
    }
    // «traveled» → «travelled»: одна гласная перед «l».
    for tail in ["ed", "ing", "er", "ers"] {
        let Some(base) = word.strip_suffix(tail).filter(|b| b.len() >= 5 && b.ends_with('l')) else { continue };
        let vowel = |back: usize| base.chars().rev().nth(back).is_some_and(|c| "aeiou".contains(c));
        if vowel(1) && !vowel(2) && encode(base, Lang::En).is_some_and(|w| forms.contains(&w)) {
            out.push(format!("{base}l{tail}"));
        }
    }
    out
}

fn dump(name: &str, mut list: Vec<(Vec<u8>, f64)>, lang: Lang, dir: &Path) {
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    let text: String = list.iter().map(|(w, f)| format!("{} {f}\n", decode(w, lang))).collect();
    let _ = fs::write(dir.join(name), text);
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let dicts = args.first().cloned().unwrap_or_else(|| PathBuf::from("dictionaries"));
    let raw = args.get(1).cloned().unwrap_or_else(|| dicts.join("raw"));
    let out = args.get(2).cloned().unwrap_or_else(|| dicts.clone());
    let params = Params::default();
    let t = Instant::now();

    // ── Русский ──────────────────────────────────────────────────────────────
    let (counts, total) = read_counts(&raw.join("ru_full.txt"), Lang::Ru);
    let forms = read_words(&raw.join("oc_forms.txt"), Lang::Ru);
    println!("[{:.1?}] ru: {} слов в субтитрах ({:.0} млн употреблений), {} форм OpenCorpora", t.elapsed(), counts.len(), total / 1e6, forms.len());
    let mut b = Builder::new(Lang::Ru, total);
    for w in &forms {
        if w.len() >= 2 || counts.get(w).is_some() {
            b.insert(w, counts.get(w).copied().unwrap_or(0.0) + UNSEEN);
        }
    }
    let (pairs, pair_total) = phrases(&raw.join("rus_sentences.tsv"), Lang::Ru);
    let mut added = 0;
    for (p, f) in &pairs {
        let joined: Vec<u8> = p.iter().copied().filter(|&c| c != 33).collect();
        if *f >= 12.0 && !b.contains(&joined) {
            b.insert(p, f / pair_total * total);
            added += 1;
        }
    }
    println!("[{:.1?}] ru: сочетаний добавлено {added} из {}", t.elapsed(), pairs.len());
    let base = b.build(params);
    let wrong = wrong_words(&dicts.join("ru_wrong.txt"));
    let cand: Vec<_> = counts
        .iter()
        .filter(|(w, f)| !forms.contains(*w) && !wrong.contains(*w) && **f >= 25.0 && w.len() >= 2 && !malformed(w, &forms))
        .map(|(w, f)| (w.clone(), *f))
        .collect();
    let n = cand.len();
    let (good, bad) = keep_real(&base, cand);
    println!("[{:.1?}] ru: из {n} слов вне OpenCorpora оставлено {}, опечатками признано {}", t.elapsed(), good.len(), bad.len());
    for (w, f) in &good {
        b.insert(w, *f);
        // Новое слово склоняется, как все: раз есть «вкусняшка», бывает и «вкусняшках».
        let text = decode(w, Lang::Ru);
        if *f >= 60.0 && w.len() >= 5 && !text.contains('-') {
            let class = match text.chars().last() {
                Some('а' | 'я') => "ж",
                Some(c) if !"еиоуыэюьй".contains(c) => "м",
                _ => "=",
            };
            for form in inflect(&text, class) {
                if let Some(form) = encode(&form, Lang::Ru).filter(|x| !b.contains(x) && !wrong.contains(x)) {
                    b.insert(&form, UNSEEN);
                }
            }
        }
    }
    for (w, f) in extra_words(&dicts.join("ru_extra.txt"), Lang::Ru) {
        b.insert(&w, f);
    }
    let ru = b.build(params);
    ru.save(&out.join("ru.skd")).expect("запись ru.skd");
    println!("[{:.1?}] ru.skd: {} записей, {:.2} МБ", t.elapsed(), ru.len(), fs::metadata(out.join("ru.skd")).unwrap().len() as f64 / 1e6);
    dump("ru_kept.txt", good, Lang::Ru, &raw);
    dump("ru_noise.txt", bad, Lang::Ru, &raw);

    // ── Английский ───────────────────────────────────────────────────────────
    let (counts, total) = read_counts(&raw.join("en_full.txt"), Lang::En);
    let forms = hunspell(&raw.join("en_US.dic"), &raw.join("en_US.aff"));
    println!("[{:.1?}] en: {} слов в субтитрах, {} форм Hunspell", t.elapsed(), counts.len(), forms.len());
    let mut b = Builder::new(Lang::En, total);
    for w in &forms {
        let f = counts.get(w).copied().unwrap_or(0.0);
        if w.len() >= 3 || f >= 20_000.0 {
            b.insert(w, f + UNSEEN);
        }
    }
    let count = |w: &[u8]| counts.get(w).copied().unwrap_or(0.0);
    let mut spelled: Vec<(Vec<u8>, f64)> = BRITISH_PAIRS
        .split_whitespace()
        .filter_map(|p| encode(p.split_once('=')?.1, Lang::En))
        .map(|w| (w.clone(), count(&w).max(20.0)))
        .collect();
    for us in &forms {
        for gb in british(&decode(us, Lang::En), &forms).iter().filter_map(|s| encode(s, Lang::En)) {
            spelled.push((gb.clone(), count(&gb).max(count(us) * 0.25).max(20.0)));
        }
    }
    spelled.retain(|(w, _)| !forms.contains(w));
    println!("[{:.1?}] en: британских написаний {}", t.elapsed(), spelled.len());
    for (w, f) in &spelled {
        b.insert(w, *f);
    }
    let base = b.build(params);
    let cand: Vec<_> = counts.iter().filter(|(w, f)| !b.contains(w) && **f >= 120.0 && w.len() >= 3).map(|(w, f)| (w.clone(), *f)).collect();
    let n = cand.len();
    let (good, bad) = keep_real(&base, cand);
    println!("[{:.1?}] en: из {n} слов вне Hunspell оставлено {}, опечатками признано {}", t.elapsed(), good.len(), bad.len());
    for (w, f) in &good {
        b.insert(w, *f);
    }
    // Термины программистов: в субтитрах их почти нет, а «printf» — не опечатка.
    let terms = read_words(&raw.join("en_terms.txt"), Lang::En);
    for w in terms.iter().filter(|w| w.len() >= 3) {
        b.insert(w, TERM);
    }
    for (w, f) in extra_words(&dicts.join("en_extra.txt"), Lang::En) {
        b.insert(&w, f);
    }
    let en = b.build(params);
    en.save(&out.join("en.skd")).expect("запись en.skd");
    println!("[{:.1?}] en.skd: {} записей, {:.2} МБ", t.elapsed(), en.len(), fs::metadata(out.join("en.skd")).unwrap().len() as f64 / 1e6);
    dump("en_british.txt", spelled, Lang::En, &raw);
    dump("en_kept.txt", good, Lang::En, &raw);
    dump("en_noise.txt", bad, Lang::En, &raw);
}
