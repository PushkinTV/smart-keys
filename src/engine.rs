//! Движок набора: помнит, что стоит слева от курсора, и на границе слова решает,
//! надо ли его исправить. От Windows не зависит — весь ввод приходит через методы.
//!
//! Главное правило: править можно только то, что движок видел сам. Щелчок мышью,
//! стрелка, вставка из буфера, смена окна — и память о строке стирается, потому что
//! иначе он удалил бы чужой текст.

use std::collections::{HashSet, VecDeque};
use std::time::Instant;

use crate::config::{AppConfig, AppMode};
use crate::corrector::{core_of, Correction, CorrectionKind, Ctx, Settings, SmartCorrector};
use crate::keyboard_geo::{detect_script, is_en_letter, is_ru_letter, switch_layout, Lang, Script};
use crate::model::Params;
use crate::secrets_guard::detect_secrets;

/// Сколько символов слева от курсора помним.
const LINE_LIMIT: usize = 200;
/// К исправленному слову возвращаются мышью почти сразу. Дальше та же опечатка —
/// просто новая опечатка, а не отказ от исправления.
const RETURN_LIMIT: usize = 40;
/// Сколько последних исправлений показывать в окне настроек.
const RECENT_LIMIT: usize = 30;
/// Под этим именем оболочка сообщает о собственном окне настроек.
pub const SETTINGS_WINDOW: &str = "smart_keys_settings";
/// Под этим — программу, которую узнать не удалось: вдруг там терминал или пароль.
pub const UNKNOWN_APP: &str = "?";

/// Русские слова в одну-две буквы, которые переводим вслед за соседом:
/// «z gjitk» → «я пошел», хотя одиночное «z» ничего не доказывает.
const RU_TINY: &[&str] = &[
    "у", "в", "и", "с", "о", "я", "к", "а", "не", "на", "по", "за", "из", "от", "до", "то", "да",
    "но", "ты", "мы", "вы", "он", "их", "им", "бы", "ли", "же", "ну", "ни", "со", "об", "ей",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Replace {
        /// Сколько символов стереть перед курсором и что напечатать вместо них.
        /// Нажатую клавишу (пробел, Enter) текст уже включает.
        backspaces: usize,
        insert_text: String,
        original: String,
        corrected: String,
        reason: &'static str,
        /// На какой язык переключить раскладку окна.
        switch_to: Option<Lang>,
    },
    WarnSecret(&'static str),
}

#[derive(Debug, Default, Clone)]
pub struct SessionStats {
    pub typos_fixed: u32,
    pub layouts_fixed: u32,
    pub reverts: u32,
    pub auto_whitelisted: u32,
    pub secrets_warned: u32,
}

/// Исправление, как его видно в окне настроек. Живёт только в памяти.
#[derive(Debug, Clone)]
pub struct Recent {
    pub typed: String,
    pub fixed: String,
    /// Слово, которое изменилось: его и защищать, если исправление не понравилось.
    pub word: String,
    pub kind: CorrectionKind,
    pub app: Option<String>,
    pub at: Instant,
    pub undone: bool,
}

#[derive(Debug, Clone)]
struct LastFix {
    /// Что было на экране до правки и что стало (обе строки вместе с пробелом).
    before: String,
    after: String,
    word: String,
    back_to: Option<Lang>,
}

pub struct TypingEngine {
    pub corrector: SmartCorrector,
    pub config: AppConfig,
    pub stats: SessionStats,
    pub config_dirty: bool,
    /// Временная пауза: в настройки не записывается, после перезапуска её нет.
    pub paused: bool,
    /// В окне настроек открыто поле, где можно попробовать исправления. Остальные его
    /// поля — для слов, которые как раз нельзя менять.
    pub trying: bool,
    /// Последние исправления, новые впереди.
    pub recent: VecDeque<Recent>,
    /// Текст слева от курсора — ровно то, что сейчас на экране.
    line: Vec<char>,
    /// Левее `line` точно ничего нет: первое слово не может оказаться обрывком.
    from_start: bool,
    /// Последнее слово пришлось переводить из чужой раскладки.
    wrong_layout: bool,
    /// Последнее слово человек вернул сам: больше его не трогаем.
    frozen: bool,
    last_fix: Option<LastFix>,
    /// Откат, который ещё может оказаться простым стиранием.
    pending_revert: Option<String>,
    /// Что исправлено в этом сообщении: где стоит слово и каким оно было. Если его
    /// стёрли и на том же месте набрали прежнее — исправление не понравилось.
    fixes: Vec<(usize, String)>,
    /// Сколько символов набрано после последнего исправления.
    since_fix: usize,
    user_words: HashSet<String>,
    warned: HashSet<&'static str>,
}

/// Какое из слов правка изменила и где оно стоит внутри неё: по нему считаются отказы.
fn changed_word(fix: &Correction) -> (String, usize) {
    let old: Vec<&str> = fix.original.split(' ').collect();
    let new: Vec<&str> = fix.corrected.split(' ').collect();
    let last = old.len() - 1;
    if old.len() != new.len() {
        return (core_of(old[last]), 0);
    }
    // В чужой раскладке короткие слова переводятся вслед за последним, главное — оно.
    let i = match fix.kind {
        CorrectionKind::Layout => last,
        _ => old.iter().zip(&new).position(|(a, b)| a != b).unwrap_or(last),
    };
    (core_of(old[i]), new[..i].iter().map(|w| w.chars().count() + 1).sum())
}

impl TypingEngine {
    pub fn new(corrector: SmartCorrector, config: AppConfig) -> Self {
        let mut engine = Self {
            corrector,
            config,
            stats: SessionStats::default(),
            config_dirty: false,
            paused: false,
            trying: false,
            recent: VecDeque::new(),
            line: Vec::with_capacity(LINE_LIMIT + 1),
            from_start: true,
            wrong_layout: false,
            frozen: false,
            last_fix: None,
            pending_revert: None,
            fixes: Vec::new(),
            since_fix: 0,
            user_words: HashSet::new(),
            warned: HashSet::new(),
        };
        engine.refresh();
        engine
    }

    pub fn set_config(&mut self, config: AppConfig) {
        self.config = config;
        self.refresh();
    }

    /// Исправляет ли программа что-нибудь прямо сейчас.
    pub fn is_on(&self) -> bool {
        self.config.enabled && !self.paused
    }

    /// Что делать в этой программе.
    pub fn mode_of(&self, process: Option<&str>) -> AppMode {
        match process {
            Some(SETTINGS_WINDOW) if !self.trying => AppMode::Off,
            Some(SETTINGS_WINDOW) => AppMode::Full,
            Some(UNKNOWN_APP) => AppMode::ProseOnly,
            _ => self.config.mode_of(process),
        }
    }

    /// Учитывает изменения в настройках: личные слова и смелость.
    pub fn refresh(&mut self) {
        self.corrector.params.threshold =
            Params::default().threshold + self.config.boldness.threshold_shift();
        self.refresh_words();
    }

    fn refresh_words(&mut self) {
        self.user_words = self.config.user_words_set();
        // Слово, попавшее в белый список после откатов, могло быть и опечаткой, которую
        // не захотели править. Предлагать как исправление можно только вписанные руками.
        let manual: Vec<String> = self
            .user_words
            .iter()
            .filter(|w| !self.config.revert_counts.contains_key(*w))
            .cloned()
            .collect();
        self.corrector.learn_user_words(manual.iter());
    }

    /// Что слева от курсора — больше неизвестно.
    pub fn forget(&mut self) {
        self.line.clear();
        self.from_start = false;
        self.wrong_layout = false;
        self.frozen = false;
        self.last_fix = None;
        self.pending_revert = None;
        // Вернулся к слову мышью или стрелками: место неизвестно, но это последнее
        // исправление и первое же набранное слово.
        let last = self.fixes.pop().filter(|_| self.since_fix <= RETURN_LIMIT);
        self.fixes.clear();
        self.fixes.extend(last.map(|(_, word)| (0, word)));
    }

    /// Курсор точно в начале пустого поля: первое слово — не обрывок.
    pub fn start_line(&mut self) {
        self.forget();
        self.fixes.clear();
        self.from_start = true;
    }

    pub fn reset_buffer(&mut self) {
        self.forget();
    }

    pub fn on_window_change(&mut self) {
        self.forget();
        self.fixes.clear();
        self.warned.clear();
    }

    /// Стрелки, Home, щелчок мышью, Ctrl+V: курсор мог оказаться где угодно.
    pub fn on_navigation(&mut self) {
        self.forget();
    }

    /// Есть ли что помнить: пока нет, следить за мышью незачем.
    pub fn is_tracking(&self) -> bool {
        !self.line.is_empty() || self.last_fix.is_some()
    }

    pub fn is_excluded(&self, process: Option<&str>) -> bool {
        self.mode_of(process) == AppMode::Off
    }

    pub fn on_char(&mut self, ch: char, process: Option<&str>) -> Action {
        let mode = self.mode_of(process);
        if !self.is_on() || mode == AppMode::Off {
            self.forget();
            return Action::None;
        }
        // Печатает дальше — значит, вернул слово осознанно, а не начал его стирать.
        if let Some(word) = self.pending_revert.take() {
            self.count_refusal(&word);
        }
        self.last_fix = None;
        self.since_fix += 1;

        let ch = if ch == '\r' { '\n' } else { ch };
        if ch.is_control() && !matches!(ch, '\n' | '\t') {
            self.forget();
            return Action::None;
        }
        let action = if ch.is_whitespace() {
            self.finish_word(ch, mode, process)
        } else {
            self.push(ch);
            self.check_secrets(ch)
        };
        match ch {
            '\n' => {
                self.forget();
                self.from_start = true;
                self.fixes.clear();
                self.warned.clear();
            }
            // Tab уводит в другое поле или подставляет подсказку.
            '\t' => self.forget(),
            _ => {}
        }
        action
    }

    fn push(&mut self, ch: char) {
        if self.line.len() >= LINE_LIMIT {
            let cut = LINE_LIMIT / 4;
            self.line.drain(..cut);
            self.from_start = false;
            self.fixes.retain(|(at, _)| *at > cut);
            for fix in &mut self.fixes {
                fix.0 -= cut;
            }
        }
        self.line.push(ch);
    }

    /// Человек вернул своё слово. После второго раза оно попадает в белый список.
    fn count_refusal(&mut self, word: &str) {
        if self.config.record_revert(word) {
            self.stats.auto_whitelisted += 1;
            self.refresh_words();
        }
        self.config_dirty = true;
    }

    fn check_secrets(&mut self, ch: char) -> Action {
        // Ключи и номера карт состоят из латиницы, цифр и знаков.
        if !self.config.secret_guard || !ch.is_ascii() {
            return Action::None;
        }
        let text: String = self.line.iter().collect();
        for label in detect_secrets(&text) {
            if self.warned.insert(label) {
                self.stats.secrets_warned += 1;
                return Action::WarnSecret(label);
            }
        }
        Action::None
    }

    /// Начало слова, которое кончается на позиции `end`.
    fn word_start(&self, end: usize) -> usize {
        self.line[..end].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1)
    }

    /// Предыдущее слово, если до него ровно один обычный пробел: (начало, текст).
    fn word_before(&self, start: usize) -> Option<(usize, String)> {
        if start < 2 || self.line[start - 1] != ' ' || self.line[start - 2].is_whitespace() {
            return None;
        }
        let begin = self.word_start(start - 1);
        Some((begin, self.line[begin..start - 1].iter().collect()))
    }

    fn finish_word(&mut self, trigger: char, mode: AppMode, process: Option<&str>) -> Action {
        let end = self.line.len();
        let start = self.word_start(end);
        if start == end {
            self.wrong_layout = false;
            self.frozen = false;
            self.push(trigger);
            return Action::None;
        }
        let token: String = self.line[start..end].iter().collect();
        let word = core_of(&token);
        if let Some(i) = self.fixes.iter().position(|(at, w)| *at == start && *w == word) {
            // Стёр исправление и набрал своё заново: значит, так и надо.
            self.fixes.remove(i);
            self.stats.reverts += 1;
            self.mark_undone(&word);
            self.count_refusal(&word);
            self.wrong_layout = false;
            self.frozen = true;
            self.push(trigger);
            return Action::None;
        }
        if start == 0 {
            self.fixes.clear();
        }
        let fix = self.decide(&token, start, trigger, mode, process);
        self.frozen = false;
        match fix {
            Some(fix) => self.apply(fix, trigger, process),
            None => {
                self.wrong_layout = false;
                self.push(trigger);
                Action::None
            }
        }
    }

    fn decide(
        &self,
        token: &str,
        start: usize,
        trigger: char,
        mode: AppMode,
        process: Option<&str>,
    ) -> Option<Correction> {
        let latin = token.chars().any(is_en_letter);
        let sends = trigger != ' ';
        let mut layout_switch = self.config.layout_switch;
        if start == 0 && sends && latin {
            // Одинокое латинское слово и сразу Enter или Tab — так вводят логин и пароль.
            // В браузере и терминале не трогаем совсем, в остальных программах разрешаем
            // только раскладку: «ghbdtn», отправленный в мессенджере.
            if mode == AppMode::ProseOnly || self.config.is_browser(process) {
                return None;
            }
        }
        // В терминале и редакторе Tab дополняет недописанное.
        if trigger == '\t' && mode == AppMode::ProseOnly {
            return None;
        }
        let before = self.word_before(start);
        let prev = before.as_ref().map(|(_, w)| w.as_str());
        let prev_lang = self.language_before(start);
        layout_switch &= token.chars().any(|c| c.is_alphabetic());
        let ctx = Ctx {
            prev: prev.filter(|w| !self.frozen && w.chars().all(|c| is_ru_letter(c) || c == '-')),
            prev_lang,
            prev_tiny_latin: prev
                .filter(|w| !self.frozen && w.len() <= 2 && w.chars().all(is_en_letter)),
            wrong_layout: self.wrong_layout,
            sentence_start: (start == 0) || prev.is_some_and(|w| w.ends_with(['.', '!', '?', ':', '…'])),
            partial: start == 0 && !self.from_start,
            no_undo: sends,
            prose_only: mode == AppMode::ProseOnly,
        };
        let set = Settings {
            user_words: &self.user_words,
            reverts: Some(&self.config.revert_counts),
            autocorrect: self.config.autocorrect && !(start == 0 && sends && latin),
            layout_switch,
            min_len: self.config.min_word_len,
        };
        let fix = self.corrector.analyze(token, &ctx, &set)?;
        // Последняя проверка: стираем только то, что действительно стоит перед курсором.
        let original: Vec<char> = fix.original.chars().collect();
        if !self.line.ends_with(&original) || fix.original == fix.corrected {
            return None;
        }
        if fix.switch_to == Some(Lang::Ru) && !self.wrong_layout && !self.frozen {
            return Some(self.widen(fix, &set));
        }
        Some(fix)
    }

    /// Язык ближайшего слова слева, пропуская числа и знаки.
    fn language_before(&self, start: usize) -> Option<Lang> {
        let text: String = self.line[..start].iter().collect();
        text.split_whitespace().rev().take(3).find_map(|w| match detect_script(w) {
            Script::Ru => Some(Lang::Ru),
            Script::En => Some(Lang::En),
            _ => None,
        })
    }

    /// Раскладка точно чужая — тогда и слова перед этим, скорее всего, были русскими:
    /// «cfv ghjdthm» → «сам проверь», хотя одиночное «cfv» ничего не доказывает.
    fn widen(&self, mut fix: Correction, set: &Settings) -> Correction {
        let mut start = self.line.len() - fix.original.chars().count();
        for _ in 0..5 {
            let Some((begin, word)) = self.word_before(start) else { break };
            let Some(alt) = self.was_russian(&word, set) else { break };
            fix.original = format!("{word} {}", fix.original);
            fix.corrected = format!("{alt} {}", fix.corrected);
            start = begin;
        }
        fix
    }

    /// Во что превратится латинское слово, если сосед набран в чужой раскладке.
    fn was_russian(&self, word: &str, set: &Settings) -> Option<String> {
        let alt = switch_layout(word, Lang::Ru);
        if RU_TINY.contains(&alt.to_lowercase().as_str()) && word.chars().all(is_en_letter) {
            return Some(alt);
        }
        let ctx = Ctx { prev_lang: Some(Lang::Ru), wrong_layout: true, ..Ctx::default() };
        let fix = self.corrector.analyze(word, &ctx, set)?;
        (fix.switch_to == Some(Lang::Ru) && fix.original == word).then_some(fix.corrected)
    }

    fn mark_undone(&mut self, word: &str) {
        if let Some(fix) = self.recent.iter_mut().find(|f| f.word == word) {
            fix.undone = true;
        }
    }

    fn apply(&mut self, fix: Correction, trigger: char, process: Option<&str>) -> Action {
        let reason = match fix.kind {
            CorrectionKind::Typo => "typo",
            CorrectionKind::Layout => "layout",
            CorrectionKind::Split => "split",
            CorrectionKind::Join => "join",
        };
        if fix.kind == CorrectionKind::Layout {
            self.stats.layouts_fixed += 1;
        } else {
            self.stats.typos_fixed += 1;
        }
        let switch_to = fix.switch_to.filter(|_| self.config.switch_system_layout);
        // Если раскладка окна не переключилась, следующее слово тоже придёт в чужой.
        self.wrong_layout = fix.kind == CorrectionKind::Layout;
        let before = format!("{}{trigger}", fix.original);
        let after = format!("{}{trigger}", fix.corrected);
        let (word, at) = changed_word(&fix);
        let from = self.line.len() - fix.original.chars().count();
        self.fixes.push((from + at, word.clone()));
        self.since_fix = 0;
        self.recent.truncate(RECENT_LIMIT - 1);
        self.recent.push_front(Recent {
            typed: fix.original.clone(),
            fixed: fix.corrected.clone(),
            word: word.clone(),
            kind: fix.kind,
            app: process.map(str::to_string),
            at: Instant::now(),
            undone: false,
        });
        self.last_fix = Some(LastFix {
            before,
            after: after.clone(),
            word,
            back_to: switch_to.map(|l| if l == Lang::Ru { Lang::En } else { Lang::Ru }),
        });
        self.replace(&fix.original, &after, fix.corrected.clone(), reason, switch_to)
    }

    /// Меняет хвост строки и считает, сколько символов достаточно стереть: общее
    /// начало остаётся на месте, поэтому текст меньше мигает.
    fn replace(
        &mut self,
        on_screen: &str,
        wanted: &str,
        corrected: String,
        reason: &'static str,
        switch_to: Option<Lang>,
    ) -> Action {
        let old: Vec<char> = on_screen.chars().collect();
        let new: Vec<char> = wanted.chars().collect();
        let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        self.line.truncate(self.line.len().saturating_sub(old.len()));
        self.line.extend(&new);
        Action::Replace {
            backspaces: old.len() - same,
            insert_text: new[same..].iter().collect(),
            original: on_screen.to_string(),
            corrected,
            reason,
            switch_to,
        }
    }

    pub fn on_backspace(&mut self, process: Option<&str>) -> Action {
        if !self.is_on() || self.is_excluded(process) {
            self.forget();
            return Action::None;
        }
        if let Some(fix) = self.last_fix.take() {
            self.stats.reverts += 1;
            self.mark_undone(&fix.word);
            self.pending_revert = Some(fix.word);
            self.wrong_layout = false;
            self.frozen = true;
            let shown = fix.before.trim_end().to_string();
            return self.replace(&fix.after, &fix.before, shown, "revert", fix.back_to);
        }
        // Стирает дальше: это правка текста, а не отказ от исправления.
        self.pending_revert = None;
        match self.line.pop() {
            Some(c) if c.is_whitespace() => {
                self.wrong_layout = false;
                self.frozen = false;
            }
            Some(_) => {}
            // Стирает то, чего мы не видели: впереди незнакомый текст.
            None => self.from_start = false,
        }
        Action::None
    }
}
