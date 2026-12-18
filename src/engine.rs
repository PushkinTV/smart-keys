use crate::config::AppConfig;
use crate::corrector::{CorrectionKind, SmartCorrector};
use crate::keyboard_geo::{detect_script, is_extra_layout_char, Lang, Script};
use crate::secrets_guard::detect_secrets;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Replace {
        backspaces: usize,
        insert_text: String,
        original: String,
        corrected: String,
        reason: &'static str,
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

#[derive(Debug, Clone)]
struct LastFix {
    original: String,
    corrected: String,
    trigger: char,
}

pub struct TypingEngine {
    pub corrector: SmartCorrector,
    pub config: AppConfig,
    pub stats: SessionStats,
    pub config_dirty: bool,
    word_buf: Vec<char>,
    line_buf: String,
    prev_word: Option<(String, char)>, // (слово без пробела, разделитель после него)
    prev_lang: Option<Lang>,
    last_fix: Option<LastFix>,
    last_warned_secrets: HashSet<&'static str>,
}

impl TypingEngine {
    pub fn new(corrector: SmartCorrector, config: AppConfig) -> Self {
        Self {
            corrector,
            config,
            stats: SessionStats::default(),
            config_dirty: false,
            word_buf: Vec::with_capacity(32),
            line_buf: String::with_capacity(180),
            prev_word: None,
            prev_lang: None,
            last_fix: None,
            last_warned_secrets: HashSet::new(),
        }
    }

    pub fn reset_buffer(&mut self) {
        self.word_buf.clear();
        self.last_fix = None;
        self.prev_word = None;
    }

    pub fn on_window_change(&mut self) {
        self.reset_buffer();
        self.line_buf.clear();
        self.prev_lang = None;
        self.last_warned_secrets.clear();
    }

    pub fn is_excluded(&self, process: Option<&str>) -> bool {
        let Some(p) = process else { return false };
        let low = p.to_lowercase();
        self.config
            .excluded_processes
            .iter()
            .any(|e| e.trim().to_lowercase() == low)
    }

    pub fn on_char(&mut self, ch: char, process: Option<&str>) -> Action {
        if !self.config.enabled || self.is_excluded(process) {
            self.reset_buffer();
            return Action::None;
        }

        if ch == '\r' || ch == '\n' {
            self.line_buf.clear();
            self.last_warned_secrets.clear();
        } else {
            self.line_buf.push(ch);
            // держим окно ~160 символов
            if self.line_buf.chars().count() > 160 {
                let skip = self.line_buf.chars().count() - 160;
                if let Some((byte_idx, _)) = self.line_buf.char_indices().nth(skip) {
                    self.line_buf.drain(..byte_idx);
                }
            }
        }

        self.last_fix = None;

        if self.config.secret_guard {
            for label in detect_secrets(&self.line_buf) {
                if !self.last_warned_secrets.contains(&label) {
                    self.last_warned_secrets.insert(label);
                    self.stats.secrets_warned += 1;
                    self.word_buf.clear();
                    return Action::WarnSecret(label);
                }
            }
        }

        if matches!(
            ch,
            ' ' | '\t' | '\n' | '\r' | '!' | '?' | ')' | '}' | ']' | '»' | '—' | '…'
        ) {
            if self.word_buf.is_empty() {
                self.prev_word = None;
                return Action::None;
            }
            let raw: String = self.word_buf.iter().collect();
            self.word_buf.clear();

            let user_words = self.config.user_words_set();

            // 0. Если предыдущее + текущее дают точное слово из словаря (напр. "слово сочетаний" -> "словосочетаний"),
            // склеиваем ДО одиночного исправления (иначе "сочетаний" может исправиться в "сочетание").
            if self.config.autocorrect && !user_words.contains(&raw.to_lowercase()) {
                if let Some((ref prev, sep)) = self.prev_word.clone() {
                    if sep == ' '
                        && prev.chars().all(|c| c.is_alphabetic())
                        && raw.chars().all(|c| c.is_alphabetic())
                    {
                        if let Some(joined) = self.corrector.try_join(prev, &raw) {
                            let full_orig = format!("{prev} {raw}");
                            self.update_lang_from(&joined);
                            self.prev_word = Some((joined.clone(), ch));
                            return self.apply_fix(full_orig, joined, CorrectionKind::Join, "", ch);
                        }
                    }
                }
            }

            // 1. Пробуем слово целиком (с учётом языка предыдущего слова для 1–2 буквенных раскладок)
            if let Some(fix) = self.corrector.correct_with_context(
                &raw,
                &user_words,
                self.config.autocorrect,
                self.config.layout_switch,
                self.config.min_word_len,
                self.prev_lang,
            ) {
                self.update_lang_from(&fix.corrected);
                self.prev_word = Some((fix.corrected.clone(), ch));
                return self.apply_fix(fix.original, fix.corrected, fix.kind, "", ch);
            }

            // 2. Отделяем завершающий знак препинания ('.', ',', ':', ';')
            if let Some(last_c) = raw.chars().last() {
                if matches!(last_c, '.' | ',' | ':' | ';') && raw.chars().count() > 1 {
                    let core = &raw[..raw.len() - last_c.len_utf8()];
                    if let Some(fix) = self.corrector.correct_with_context(
                        core,
                        &user_words,
                        self.config.autocorrect,
                        self.config.layout_switch,
                        self.config.min_word_len,
                        self.prev_lang,
                    ) {
                        let tail = last_c.to_string();
                        self.update_lang_from(&fix.corrected);
                        self.prev_word = None;
                        return self.apply_fix(fix.original, fix.corrected, fix.kind, &tail, ch);
                    }
                }
            }

            let clean_for_lang = raw.trim_end_matches(|c| matches!(c, '.' | ',' | ':' | ';'));
            self.update_lang_from(clean_for_lang);
            self.prev_word = if raw == clean_for_lang {
                Some((raw, ch))
            } else {
                None
            };
            return Action::None;
        }

        if is_extra_layout_char(ch) && self.word_buf.iter().all(|c| c.is_ascii()) {
            if self.word_buf.len() < 40 {
                self.word_buf.push(ch);
            }
            return Action::None;
        }

        if ch.is_alphabetic()
            || ch.is_ascii_digit()
            || matches!(ch, '\'' | '-' | '_' | '/' | '@' | ':' | '.' | ',')
        {
            if self.word_buf.len() < 60 {
                self.word_buf.push(ch);
            } else {
                self.word_buf.clear();
            }
            return Action::None;
        }

        self.word_buf.clear();
        Action::None
    }

    fn update_lang_from(&mut self, word: &str) {
        if word.is_empty() {
            return;
        }
        match detect_script(word) {
            Script::Ru => self.prev_lang = Some(Lang::Ru),
            Script::En => self.prev_lang = Some(Lang::En),
            _ => {}
        }
    }

    fn apply_fix(
        &mut self,
        original: String,
        corrected: String,
        kind: CorrectionKind,
        tail: &str,
        trigger: char,
    ) -> Action {
        let reason = match kind {
            CorrectionKind::Typo => {
                self.stats.typos_fixed += 1;
                self.config.record_typo(&original);
                self.config_dirty = true;
                "typo"
            }
            CorrectionKind::Layout => {
                self.stats.layouts_fixed += 1;
                "layout"
            }
            CorrectionKind::Split => {
                self.stats.typos_fixed += 1;
                self.config.record_typo(&original);
                self.config_dirty = true;
                "split"
            }
            CorrectionKind::Join => {
                self.stats.typos_fixed += 1;
                self.config.record_typo(&original);
                self.config_dirty = true;
                "join"
            }
        };
        let backspaces = original.chars().count() + tail.chars().count();
        let mut insert_text = corrected.clone();
        insert_text.push_str(tail);
        insert_text.push(trigger);

        let full_orig = format!("{original}{tail}");
        let full_corr = format!("{corrected}{tail}");
        self.last_fix = Some(LastFix {
            original: original.clone(),
            corrected: full_corr.clone(),
            trigger,
        });
        // Для отката сохраняем точный tail в original-последовательности
        if !tail.is_empty() {
            if let Some(lf) = self.last_fix.as_mut() {
                lf.original = full_orig;
            }
        }
        Action::Replace {
            backspaces,
            insert_text,
            original,
            corrected,
            reason,
        }
    }

    pub fn on_backspace(&mut self, process: Option<&str>) -> Action {
        if !self.config.enabled || self.is_excluded(process) {
            self.reset_buffer();
            return Action::None;
        }
        self.line_buf.pop();

        if let Some(fix) = self.last_fix.take() {
            self.stats.reverts += 1;
            let clean_orig = fix.original.trim_end_matches(|c| matches!(c, '.' | ',' | ':' | ';'));
            if self.config.record_revert(clean_orig) {
                self.stats.auto_whitelisted += 1;
            }
            self.config_dirty = true;
            let mut insert_text = fix.original.clone();
            insert_text.push(fix.trigger);
            return Action::Replace {
                backspaces: fix.corrected.chars().count() + 1,
                insert_text,
                original: fix.corrected,
                corrected: fix.original,
                reason: "revert",
            };
        }

        self.word_buf.pop();
        Action::None
    }

    pub fn on_navigation(&mut self) {
        self.reset_buffer();
    }
}
