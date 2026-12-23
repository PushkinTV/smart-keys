//! Что делать с каждым нажатием и в каком порядке отдавать нажатия рабочему столу.
//!
//! Все нажатия проходят через нас, поэтому порядок держится сам: пока печатается замена,
//! клавиши человека ждут в очереди. Ни устройств, ни часов здесь нет, только события и
//! время, — поэтому всё это проверяется обычными тестами.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use smart_keys::config::{AppConfig, AppMode};
use smart_keys::engine::{Action, TypingEngine, SETTINGS_WINDOW, UNKNOWN_APP};
use smart_keys::keyboard_geo::Lang;
use smart_keys::panel::{self, Command, Effects, Extras, Flag};
use xkbcommon::xkb;

use super::evdev::Bits;
use super::layouts::{sym, Layouts, Mods, Stroke, KEY_BACKSPACE, KEY_SPACE};
use super::link::{Focus, FromKeyboard, Status, ToKeyboard};

/// Пауза подольше: между нажатиями, которые мешают друг другу (`Kind::clashes`), и между
/// буквами и новой раскладкой.
const STEP_MS: u64 = 25;
/// Столько ждём, пока рабочий стол переключит раскладку. Дольше держать клавиши человека
/// нельзя, а не дождавшись, печатать нельзя: получились бы другие буквы.
const LAYOUT_MS: u64 = 250;
/// Если рабочий стол не сказал, когда начинает повторять зажатую клавишу.
const REPEAT_DELAY_MS: u64 = 400;
/// Чуть раньше срока: наши часы и часы рабочего стола идут не вместе.
const REPEAT_MARGIN_MS: u64 = 40;
/// О поле пароля говорит сама программа, о смене окна — рабочий стол, и новости приходят
/// в любом порядке. Пришли почти вместе — значит, они об одном.
const TOGETHER_MS: u64 = 500;

/// Пауза между нажатиями, которые отдаём мы: это исправление и то, что человек набрал, пока
/// оно печаталось. Рабочий стол берёт события из очереди ядра, где всего 64 места: пока он
/// занят другим, лишнее пропало бы.
const GAP_MS: u64 = 4;
/// То же, если нажатия проходят через службу ввода. IBus из Ubuntu 24.04 не успевал отвечать
/// по порядку, и буквы терялись или менялись местами: обычным окнам хватило бы 5 мс, а старым
/// программам для X11 на загруженном компьютере нужны все 12.
const SERVICE_GAP_MS: u64 = 12;

/// Лампочки, по которым видно, что включено: Num Lock и Caps Lock.
const LAMPS: [&str; 2] = [xkb::LED_NAME_NUM, xkb::LED_NAME_CAPS];

/// Клавиатура: её виртуальная половина и второй процесс.
pub trait Host {
    fn key(&mut self, code: u16, value: i32);
    fn tell(&mut self, message: FromKeyboard);
}

/// Одно нажатие (1), повтор (2) или отпускание (0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub code: u16,
    pub value: i32,
    pub at: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Letter,
    Space,
    Erase,
    Enter,
}

impl Kind {
    /// Нужна ли между этим нажатием и следующим пауза подольше.
    fn clashes(self, next: Kind, careful: bool, service: bool) -> bool {
        // Программа в терминале читает всё, что накопилось, одним куском. Стирание вперемешку
        // с текстом она может разобрать неверно, а Enter сразу после текста принять за перенос
        // строки из вставки.
        let text = |kind| matches!(kind, Kind::Letter | Kind::Space);
        let mixed = self != next && !(text(self) && text(next));
        // Букву служба ввода вставляет сама, а остальное возвращает рабочему столу в очередь,
        // и буква могла бы обогнать.
        let overtakes = self != Kind::Letter && next == Kind::Letter;
        careful && mixed || service && overtakes
    }
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Переключить раскладку и дождаться этого. `vital` — без неё дальше нельзя.
    Layout { index: usize, vital: bool },
    /// Отпустить всё зажатое: чужой Shift испортил бы буквы.
    Lift,
    /// Нажать и сразу отпустить.
    Tap(u16, Kind),
    /// Зажать и отпустить Shift. А клавишу, которая закончила слово, отпустит сам человек.
    Press(u16, Option<Kind>),
    Release(u16),
    /// Снова зажать то, что человек держит.
    Restore,
}

/// Что и когда ушло рабочему столу.
#[derive(Debug, Clone, Copy, Default)]
struct Given {
    at: u64,
    /// Отдали мы, а не человек прямо сейчас.
    own: bool,
}

/// Ритм: когда можно нажать следующую клавишу.
#[derive(Default)]
struct Pace {
    /// Нажатия проходят через службу ввода.
    service: bool,
    /// Терминал или редактор.
    careful: bool,
    last: Given,
    /// Последнее, что меняло текст.
    kind: Kind,
    text: Given,
}

impl Pace {
    fn note(&mut self, kind: Option<Kind>, own: bool, now: u64) {
        self.last = Given { at: now, own };
        if let Some(kind) = kind {
            (self.kind, self.text) = (kind, self.last);
        }
    }

    /// Когда пройдут обе паузы: после прошлого нажатия и после того, что меняло текст.
    fn pauses(&self, kind: Option<Kind>) -> (u64, u64) {
        let gap = if self.service { SERVICE_GAP_MS } else { GAP_MS };
        let clashes = kind.is_some_and(|next| self.kind.clashes(next, self.careful, self.service));
        (self.last.at + gap, if clashes { self.text.at + STEP_MS } else { 0 })
    }

    /// Когда можно нажать нам; `None` — прямо сейчас.
    fn wait(&self, kind: Option<Kind>, now: u64) -> Option<u64> {
        let (gap, step) = self.pauses(kind);
        Some(gap.max(step)).filter(|at| now < *at)
    }

    /// Надо ли подождать человеку. Он ждёт только после наших нажатий.
    fn holds(&self, kind: Option<Kind>, now: u64) -> bool {
        let (gap, step) = self.pauses(kind);
        self.last.own && now < gap || self.text.own && now < step
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Hotkey {
    code: u16,
    mods: Mods,
}

/// Что клавиша делает с текстом.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meaning {
    Char(char),
    Erase,
    /// Уводит курсор или меняет текст неизвестно как.
    Moves,
    /// Левее курсора ничего не меняет.
    Nothing,
}

fn is_modifier(sym: u32) -> bool {
    // Shift, Ctrl, Alt и их родня; переключатели раскладок; Num Lock и Scroll Lock.
    matches!(sym, 0xffe1..=0xffee | 0xfe01..=0xfe13 | 0xff7e | 0xff7f | 0xff14)
}

fn meaning_of(sym: u32, ch: Option<char>) -> Meaning {
    let printed = ch.filter(|c| !c.is_control());
    match sym {
        sym::BACKSPACE => Meaning::Erase,
        // Enter, Tab и они же на цифровом блоке.
        sym::RETURN | 0xff8d | 0xfe34 => Meaning::Char('\n'),
        sym::TAB | 0xff89 | 0xfe20 => Meaning::Char('\t'),
        // Pause, Print Screen, Delete.
        0xff13 | 0xff15 | 0xff61 | sym::DELETE | 0xff9f => Meaning::Nothing,
        // Цифровой блок: цифры или стрелки — как включён Num Lock.
        0xff80..=0xffbd => printed.map_or(Meaning::Moves, Meaning::Char),
        // Esc, стрелки, Insert, F1–F35, Compose и надстрочные знаки.
        0xff00..=0xffff | 0xfe50..=0xfe93 => Meaning::Moves,
        // Клавиши «вырезать», «вставить», «назад», «вперёд»; громкость и яркость — нет.
        0x1008_ff58 | 0x1008_ff6d | 0x1008_ff26 | 0x1008_ff27 => Meaning::Moves,
        _ => printed.map_or(Meaning::Nothing, Meaning::Char),
    }
}

pub struct Typist {
    engine: TypingEngine,
    layouts: Layouts,
    can_switch: bool,
    focus: Focus,
    /// С какого времени курсор в поле пароля.
    password: Option<u64>,
    hotkey: Option<Hotkey>,
    repeat_delay: u64,

    /// Какие лампочки горят; `None` — рабочий стол о ней ещё не говорил.
    lamps: [Option<bool>; LAMPS.len()],

    /// Что рабочий стол видит нажатым.
    down: Bits,
    /// Нажатия, которых он не видел: повторы и отпускание ему тоже не показываем.
    eaten: Bits,
    steps: VecDeque<Step>,
    /// Клавиши человека, нажатые, пока печатается замена.
    held: VecDeque<Key>,
    /// Shift и подобное, отпущенные на время замены.
    lifted: Vec<u16>,
    /// Клавиша, с которой началась замена: вернём её, если замена не удалась.
    cause: Option<u16>,
    layout_deadline: Option<u64>,
    pace: Pace,
    last_press: Option<(u16, u64)>,
    /// В строке уже есть законченное слово.
    has_words: bool,

    pause_until: Option<u64>,
    last_app: Option<String>,
    status: Option<Status>,
    panel_open: bool,
    panel_stale: bool,
    about: Extras,
}

impl Typist {
    pub fn new(engine: TypingEngine) -> Self {
        Self {
            engine,
            layouts: Layouts::none(),
            can_switch: false,
            focus: Focus { private: true, ..Focus::default() },
            password: None,
            hotkey: None,
            repeat_delay: REPEAT_DELAY_MS,
            lamps: [None; LAMPS.len()],
            down: Bits::EMPTY,
            eaten: Bits::EMPTY,
            steps: VecDeque::new(),
            held: VecDeque::new(),
            lifted: Vec::new(),
            cause: None,
            layout_deadline: None,
            pace: Pace { service: true, ..Pace::default() },
            last_press: None,
            has_words: false,
            pause_until: None,
            last_app: None,
            status: None,
            panel_open: false,
            panel_stale: false,
            about: Extras::default(),
        }
    }

    // ── Нажатия ─────────────────────────────────────────────────────────────

    pub fn on_key(&mut self, host: &mut impl Host, key: Key, now: u64) {
        let kind = self.kind_of(key);
        if self.is_busy() || self.pace.holds(kind, now) && !self.is_idle(key) {
            self.held.push_back(key);
        } else {
            self.handle(host, key, false, now);
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.steps.is_empty() || !self.held.is_empty()
    }

    /// Отпустить букву можно когда угодно. С Shift не так: он меняет соседние.
    fn is_idle(&mut self, key: Key) -> bool {
        key.value == 0 && !is_modifier(self.layouts.look(key.code).0)
    }

    /// Отпускания и Shift сами по себе ничего не вводят: у них рода нет.
    fn kind_of(&mut self, key: Key) -> Option<Kind> {
        if key.value == 0 {
            return None;
        }
        match self.layouts.look(key.code).0 {
            s if is_modifier(s) => None,
            sym::BACKSPACE => Some(Kind::Erase),
            sym::RETURN | 0xff8d => Some(Kind::Enter),
            sym::SPACE => Some(Kind::Space),
            _ => Some(Kind::Letter),
        }
    }

    /// Щелчок переставляет курсор.
    pub fn on_click(&mut self) {
        self.forget();
    }

    pub fn forget(&mut self) {
        self.engine.forget();
        self.has_words = false;
    }

    fn handle(&mut self, host: &mut impl Host, key: Key, queued: bool, now: u64) {
        match key.value {
            0 => {
                if self.last_press.is_some_and(|(code, _)| code == key.code) {
                    self.notice_hold(key.at);
                    self.last_press = None;
                }
                if !self.is_idle(key) {
                    self.pace.note(None, queued, now);
                }
                if !self.eaten.set(key.code, false) {
                    self.emit(host, key.code, 0);
                }
            }
            1 => self.press(host, key, queued, now),
            _ if self.eaten.has(key.code) => {}
            _ => self.emit(host, key.code, key.value),
        }
    }

    /// Клавишу держали так долго, что рабочий стол начал её повторять. Сколько символов
    /// он успел напечатать или стереть, мы не знаем.
    fn notice_hold(&mut self, at: u64) {
        let limit = self.repeat_delay.saturating_sub(REPEAT_MARGIN_MS);
        if self.last_press.is_some_and(|(_, since)| at.saturating_sub(since) >= limit) {
            self.forget();
        }
    }

    /// Отдаёт событие рабочему столу и запоминает, что он теперь видит.
    fn emit(&mut self, host: &mut impl Host, code: u16, value: i32) {
        match value {
            2 if !self.down.has(code) => return,
            2 => {}
            _ if !self.down.set(code, value != 0) => return,
            _ => self.layouts.follow(code, value != 0),
        }
        host.key(code, value);
    }

    fn pass(&mut self, host: &mut impl Host, code: u16, kind: Option<Kind>, queued: bool, now: u64) {
        self.emit(host, code, 1);
        self.pace.note(kind, queued, now);
    }

    fn press(&mut self, host: &mut impl Host, key: Key, queued: bool, now: u64) {
        let code = key.code;
        let kind = self.kind_of(key);
        let (sym, ch) = self.layouts.look(code);
        if is_modifier(sym) {
            return self.pass(host, code, None, queued, now);
        }
        self.notice_hold(key.at);
        self.last_press = Some((code, key.at));

        let mods = self.layouts.mods();
        if self.hotkey == Some(Hotkey { code, mods }) {
            self.eaten.set(code, true);
            let on = !self.engine.is_on();
            return self.run(host, Command::Enable { on }, now);
        }
        let meaning = meaning_of(sym, ch);
        let action = catch_unwind(AssertUnwindSafe(|| self.think(meaning, mods, code))).unwrap_or_else(|_| {
            // Место сбоя уже в журнале. Слово останется как есть, но клавиша дойдёт.
            self.forget();
            Action::None
        });
        if std::mem::take(&mut self.engine.config_dirty) {
            host.tell(FromKeyboard::Save(Box::new(self.engine.config.clone())));
            self.panel_stale = true;
        }
        match action {
            Action::None => {}
            Action::WarnSecret(label) => {
                let sound = self.engine.config.sound_on_secret;
                host.tell(FromKeyboard::Secret { label: label.to_string(), sound });
            }
            Action::Replace { backspaces, insert_text, switch_to, .. } => {
                self.panel_stale = true;
                let trigger = ch_typed(sym, ch).filter(|c| c.is_whitespace());
                if self.replace(code, trigger, kind, backspaces, &insert_text, switch_to) {
                    return;
                }
                // Напечатать исправление нечем: пусть всё остаётся как набрано.
                self.forget();
            }
        }
        self.pass(host, code, kind, queued, now);
    }

    /// Рассказывает движку о нажатии и спрашивает, что делать.
    fn think(&mut self, meaning: Meaning, mods: Mods, code: u16) -> Action {
        #[cfg(feature = "faults")]
        misbehave(code);
        let app = self.focus.app.clone().unwrap_or_else(|| UNKNOWN_APP.to_string());
        let mode = self.engine.mode_of(Some(&app));
        self.pace.careful = mode == AppMode::ProseOnly;
        if mods.ctrl || mods.alt || mods.logo {
            if !self.is_harmless(meaning, mods, code, mode) {
                self.forget();
            }
            return Action::None;
        }
        let config = &self.engine.config;
        let game = self.focus.fullscreen && config.auto_pause_fullscreen && !config.is_text_app(Some(&app));
        match meaning {
            Meaning::Nothing => return Action::None,
            Meaning::Moves => {
                self.forget();
                return Action::None;
            }
            _ if self.focus.private || self.password.is_some() || game => {
                self.forget();
                return Action::None;
            }
            _ => {}
        }
        if app != SETTINGS_WINDOW && app != UNKNOWN_APP && self.last_app.as_ref() != Some(&app) {
            self.last_app = Some(app.clone());
            self.panel_stale = true;
        }
        let Meaning::Char(ch) = meaning else { return self.engine.on_backspace(Some(&app)) };
        if app == UNKNOWN_APP && !self.has_words && matches!(ch, '\n' | '\t') {
            // Кто спрашивает, неизвестно, а слово в строке одно. Так вводят пароль.
            self.forget();
            if ch == '\n' {
                self.engine.start_line();
            }
            return Action::None;
        }
        self.has_words = !matches!(ch, '\n' | '\t') && (self.has_words || ch == ' ');
        self.engine.on_char(ch, Some(&app))
    }

    /// Сочетания, после которых строка остаётся прежней.
    fn is_harmless(&mut self, meaning: Meaning, mods: Mods, code: u16, mode: AppMode) -> bool {
        // Super+пробел в большинстве рабочих столов переключает раскладку.
        if mods.logo && !mods.ctrl && !mods.alt {
            return meaning == Meaning::Char(' ');
        }
        // Копировать и сохранить. В терминале Ctrl+C бросает строку недописанной.
        let is = |layouts: &mut Layouts, ch, usual| layouts.latin_key(ch).unwrap_or(usual) == code;
        mods.ctrl
            && !mods.alt
            && mode != AppMode::ProseOnly
            && (is(&mut self.layouts, 'c', 46) || is(&mut self.layouts, 's', 31))
    }

    // ── Замена ──────────────────────────────────────────────────────────────

    /// Ставит замену в очередь. `false` — нужных букв не набрать ни в одной раскладке.
    fn replace(
        &mut self,
        code: u16,
        trigger: Option<char>,
        kind: Option<Kind>,
        backspaces: usize,
        text: &str,
        switch_to: Option<Lang>,
    ) -> bool {
        // Клавишу, закончившую слово, нажмём настоящую: с Shift, если человек его держит.
        let text = trigger.and_then(|t| text.strip_suffix(t)).unwrap_or(text);
        let current = self.layouts.current();
        let after = switch_to.and_then(|lang| self.layouts.find(lang)).unwrap_or(current);
        let mut tries = vec![after, current];
        tries.extend([Lang::Ru, Lang::En].into_iter().filter_map(|l| self.layouts.find(l)));
        if !self.can_switch {
            tries = vec![current];
        }
        let found = tries.into_iter().find_map(|i| Some((i, self.layouts.strokes_for(i, text)?)));
        let (Some((typing, strokes)), Some(erase)) = (found, self.layouts.key_for(sym::BACKSPACE, KEY_BACKSPACE))
        else {
            return false;
        };
        // Раскладку меняем до того, как что-то стёрли: не переключится — слово цело.
        if typing != current {
            self.steps.push_back(Step::Layout { index: typing, vital: true });
        }
        self.steps.push_back(Step::Lift);
        self.steps.extend((0..backspaces).map(|_| Step::Tap(erase, Kind::Erase)));
        for Stroke { code, shift, level3 } in strokes {
            let holders = [shift, level3].into_iter().flatten();
            self.steps.extend(holders.clone().map(|c| Step::Press(c, None)));
            self.steps.push_back(Step::Tap(code, if code == KEY_SPACE { Kind::Space } else { Kind::Letter }));
            self.steps.extend(holders.map(Step::Release));
        }
        if self.can_switch && after != typing {
            self.steps.push_back(Step::Layout { index: after, vital: false });
        }
        self.steps.push_back(Step::Restore);
        match trigger {
            Some(_) => self.steps.push_back(Step::Press(code, kind)),
            None => drop(self.eaten.set(code, true)),
        }
        self.cause = Some(code);
        true
    }

    /// Делает всё, что уже пора. Возвращает, когда позвать снова.
    pub fn pump(&mut self, host: &mut impl Host, now: u64) -> Option<u64> {
        loop {
            if let Some(step) = self.steps.front().copied() {
                if let Err(at) = self.step(host, step, now) {
                    return Some(at);
                }
            } else {
                let Some(key) = self.held.front().copied() else { break };
                let kind = self.kind_of(key);
                if let Some(at) = self.pace.wait(kind, now).filter(|_| !self.is_idle(key)) {
                    return Some(at);
                }
                self.held.pop_front();
                self.handle(host, key, true, now);
            }
        }
        if self.pause_until.is_some_and(|at| now >= at) {
            self.run(host, Command::Enable { on: true }, now);
        }
        self.pause_until
    }

    /// Выполняет один шаг замены. `Err` — ещё рано, вот когда попробовать снова.
    fn step(&mut self, host: &mut impl Host, step: Step, now: u64) -> Result<(), u64> {
        let kind = match step {
            Step::Tap(_, kind) => Some(kind),
            Step::Press(_, kind) => kind,
            _ => None,
        };
        let matters = match step {
            Step::Layout { .. } => false,
            Step::Lift => !self.shifts().is_empty(),
            Step::Restore => !self.lifted.is_empty(),
            _ => true,
        };
        if let Some(at) = self.pace.wait(kind, now).filter(|_| matters) {
            return Err(at);
        }
        match step {
            Step::Layout { index, vital } => {
                if self.layouts.current() != index {
                    // Нажатия идут к рабочему столу одним путём, просьба — другим и быстрее:
                    // последние буквы вышли бы уже в новой раскладке. Перед самой заменой это
                    // не страшно: те буквы сотрутся. Но служба ввода, переключаясь, могла бы их
                    // и потерять, и тогда стёрлось бы лишнее.
                    let arrived = self.pace.text.at + STEP_MS;
                    if (!vital || self.pace.service) && now < arrived {
                        return Err(arrived);
                    }
                    let deadline = match self.layout_deadline {
                        Some(at) => at,
                        None => {
                            host.tell(FromKeyboard::SetLayout(index));
                            *self.layout_deadline.insert(now + LAYOUT_MS)
                        }
                    };
                    if now < deadline {
                        return Err(deadline);
                    }
                    if vital {
                        self.give_up(host, now);
                        return Ok(());
                    }
                }
                if self.layout_deadline.take().is_some() {
                    // Переключились только что: следующее нажатие — после обычной паузы.
                    self.pace.note(None, true, now);
                }
            }
            Step::Lift => {
                self.lifted = self.shifts();
                for code in self.down.iter().collect::<Vec<_>>() {
                    if self.lifted.contains(&code) || !is_modifier(self.layouts.look(code).0) {
                        self.emit(host, code, 0);
                    }
                }
            }
            Step::Tap(code, _) => [1, 0].into_iter().for_each(|value| self.emit(host, code, value)),
            Step::Press(code, _) => self.emit(host, code, 1),
            Step::Release(code) => self.emit(host, code, 0),
            Step::Restore => self.restore(host),
        }
        if matters {
            self.pace.note(kind, true, now);
        }
        self.steps.pop_front();
        Ok(())
    }

    /// Зажатое, от чего зависят буквы.
    fn shifts(&mut self) -> Vec<u16> {
        let down: Vec<u16> = self.down.iter().collect();
        let spoils = |code: &u16| matches!(self.layouts.look(*code).0, sym::SHIFT_L | sym::SHIFT_R | sym::LEVEL3_SHIFT);
        down.into_iter().filter(spoils).collect()
    }

    fn restore(&mut self, host: &mut impl Host) {
        for code in std::mem::take(&mut self.lifted) {
            self.emit(host, code, 1);
        }
    }

    /// Раскладка не переключилась. Ничего ещё не стёрто: отдаём нажатую клавишу как есть.
    fn give_up(&mut self, host: &mut impl Host, now: u64) {
        // Опоздавшее переключение сбило бы человека сильнее, чем неисправленное слово.
        host.tell(FromKeyboard::SetLayout(self.layouts.current()));
        self.drop_steps(host);
        self.forget();
        if let Some(code) = self.cause.take() {
            self.eaten.set(code, false);
            self.pass(host, code, None, true, now);
        }
    }

    /// Остаток замены больше некому предназначен.
    fn drop_steps(&mut self, host: &mut impl Host) {
        // Наш Shift, если он уже нажат: его отпускание осталось в очереди без нажатия.
        let mut ahead = Bits::EMPTY;
        for step in std::mem::take(&mut self.steps) {
            match step {
                Step::Press(code, _) => drop(ahead.set(code, true)),
                Step::Release(code) if !ahead.has(code) => self.emit(host, code, 0),
                _ => {}
            }
        }
        self.layout_deadline = None;
        self.restore(host);
    }

    /// Отпускает всё и забывает набранное: клавиатуру отдают обратно.
    pub fn rest(&mut self, host: &mut impl Host) {
        self.steps.clear();
        self.held.clear();
        self.lifted.clear();
        self.layout_deadline = None;
        self.eaten = Bits::EMPTY;
        self.last_press = None;
        for code in self.down.iter().collect::<Vec<_>>() {
            self.emit(host, code, 0);
        }
        self.engine.on_window_change();
        self.has_words = false;
    }

    // ── Новости от рабочего стола ───────────────────────────────────────────

    pub fn on_led(&mut self, led: u16, on: bool) {
        if let Some(lamp) = self.lamps.get_mut(led as usize) {
            *lamp = Some(on);
            self.layouts.follow_led(LAMPS[led as usize], on);
        }
    }

    pub fn on_message(&mut self, host: &mut impl Host, message: ToKeyboard, now: u64) {
        match message {
            ToKeyboard::Config(config) => self.set_config(*config),
            ToKeyboard::Keymap { keymaps, current, can_switch } => {
                self.drop_steps(host);
                let mut fresh = Layouts::new(&keymaps, current, self.down.iter().collect::<Vec<_>>().into_iter());
                fresh.inherit(&self.layouts);
                for (name, lamp) in LAMPS.into_iter().zip(self.lamps) {
                    lamp.into_iter().for_each(|on| fresh.follow_led(name, on));
                }
                self.layouts = fresh;
                self.can_switch = can_switch && self.layouts.len() > 1;
                self.set_hotkey();
                self.forget();
            }
            ToKeyboard::Layout(index) => self.layouts.set_current(index),
            ToKeyboard::RepeatDelay(ms) => self.repeat_delay = ms.max(2 * REPEAT_MARGIN_MS),
            ToKeyboard::InputService(works) => self.pace.service = works,
            ToKeyboard::Focus(focus) => self.set_focus(host, focus, now),
            ToKeyboard::Password(on) => {
                self.password = on.then_some(now);
                self.forget();
            }
            ToKeyboard::Command(line) => {
                if let Ok(command) = serde_json::from_str(&line) {
                    self.run(host, command, now);
                }
            }
            ToKeyboard::PanelOpen(open) => {
                self.panel_open = open;
                self.panel_stale = open;
                self.engine.trying &= open;
            }
            ToKeyboard::About { config, autostart, needs } => {
                self.about = Extras { config, autostart, needs: needs.as_deref().and_then(known_need), ..Extras::default() };
                self.panel_stale = true;
            }
            // Это касается устройств, а не набора.
            ToKeyboard::Allowed(_) | ToKeyboard::Ready => {}
        }
    }

    fn set_focus(&mut self, host: &mut impl Host, mut focus: Focus, now: u64) {
        focus.private |= focus.app.as_deref().is_some_and(is_private);
        let moved = (focus.window, &focus.app) != (self.focus.window, &self.focus.app);
        if moved {
            // Остаток замены предназначен не этому окну.
            self.drop_steps(host);
            self.engine.on_window_change();
            self.has_words = false;
            self.password = self.password.filter(|at| now.saturating_sub(*at) < TOGETHER_MS);
        } else if focus.private != self.focus.private {
            self.forget();
        }
        self.focus = focus;
    }

    fn set_config(&mut self, config: AppConfig) {
        self.engine.set_config(config);
        self.set_hotkey();
        self.panel_stale = true;
    }

    fn set_hotkey(&mut self) {
        let text = self.engine.config.pause_hotkey.clone();
        self.hotkey = parse_hotkey(&text, |ch| self.layouts.latin_key(ch));
    }

    /// Выполняет команду — из меню, с клавиатуры или из окна настроек.
    fn run(&mut self, host: &mut impl Host, command: Command, now: u64) {
        let Effects { save, switched, hotkey, autostart, grant_access, quit } = panel::apply(command, &mut self.engine);
        self.has_words = false;
        self.panel_stale = true;
        if let Some(pause) = switched {
            self.pause_until = pause.map(|left| now + left.as_millis() as u64);
        }
        if hotkey {
            self.set_hotkey();
        }
        if let Some(on) = autostart {
            host.tell(FromKeyboard::Autostart(on));
        }
        if save {
            host.tell(FromKeyboard::Save(Box::new(self.engine.config.clone())));
        }
        if grant_access {
            host.tell(FromKeyboard::GrantAccess);
        }
        if quit {
            host.tell(FromKeyboard::Quit);
        }
    }

    /// Сообщает трею и окну настроек, что изменилось. Зовётся, когда печатать нечего.
    pub fn report(&mut self, host: &mut impl Host, now: u64) {
        let config = &self.engine.config;
        let status = Status {
            on: self.engine.is_on(),
            ready: self.engine.corrector.is_ready(),
            autocorrect: config.autocorrect,
            layout_switch: config.layout_switch,
            hotkey: if self.hotkey.is_some() { config.pause_hotkey.trim().to_string() } else { String::new() },
            last_app: self.last_app.clone().map(|app| {
                let mode = config.mode_of(Some(&app));
                (app, mode)
            }),
        };
        if self.status.as_ref() != Some(&status) {
            host.tell(FromKeyboard::Status(status.clone()));
            self.status = Some(status);
        }
        if std::mem::take(&mut self.panel_stale) && self.panel_open {
            let extras = Extras {
                hotkey_ok: self.hotkey.is_some(),
                pause_left: self.pause_until.map(|at| Duration::from_millis(at.saturating_sub(now))),
                last_app: self.last_app.clone(),
                unsupported: if self.can_switch { &[] } else { &[Flag::LayoutSwitch, Flag::SwitchSystemLayout] },
                ..self.about.clone()
            };
            host.tell(FromKeyboard::Panel(panel::state(&self.engine, &extras)));
        }
    }
}

/// Поломки по заказу: проверяем, что клавиатура их переживёт.
#[cfg(feature = "faults")]
fn misbehave(code: u16) {
    const F13: u16 = 183;
    match code.wrapping_sub(F13) {
        0 => panic!("сбой по заказу"),
        1 => loop {
            std::hint::spin_loop();
        },
        2 => std::process::abort(),
        _ => {}
    }
}

fn ch_typed(sym: u32, ch: Option<char>) -> Option<char> {
    match meaning_of(sym, ch) {
        Meaning::Char(ch) => Some(ch),
        _ => None,
    }
}

/// Меню и строка запуска KDE, запросы паролей. Исправленная команда запустила бы не то, а
/// исправленный пароль не подошёл бы. Узнаём их по имени: о поле пароля рассказывают не все
/// (см. `passwords.rs`).
fn is_private(app: &str) -> bool {
    const KDE: [&str; 12] = [
        "plasmashell", "krunner", "emojier", "kscreenlocker_greet", "kdesu", "kded5", "kded6", "kiod5", "kiod6",
        "kwalletd5", "kwalletd6", "ksecretd",
    ];
    const ASKING: [&str; 4] = ["polkit", "policykit", "pinentry", "askpass"];
    let name = app.rsplit('.').next().unwrap_or_default();
    KDE.contains(&name) || ASKING.iter().any(|part| name.contains(part))
}

fn known_need(name: &str) -> Option<&'static str> {
    ["input", "gnome_extension", "desktop", "layer", "taken"].into_iter().find(|n| *n == name)
}

/// «Ctrl+Alt+P» → зажатые клавиши и код самой клавиши.
fn parse_hotkey(text: &str, mut latin_key: impl FnMut(char) -> Option<u16>) -> Option<Hotkey> {
    /// Буквы и цифры на обычной клавиатуре, по порядку кодов.
    const ROWS: [(&str, u16); 4] = [("1234567890", 2), ("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    let mut mods = Mods::default();
    let mut code = None;
    for part in text.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" => mods.alt = true,
            "shift" => mods.shift = true,
            "win" | "super" => mods.logo = true,
            key => {
                let first = key.chars().next()?;
                code = Some(if key.chars().count() == 1 {
                    let usual = ROWS.iter().find_map(|(row, from)| Some(*from + row.find(first)? as u16))?;
                    latin_key(first).unwrap_or(usual)
                } else {
                    match key.strip_prefix('f')?.parse::<u16>().ok()? {
                        n @ 1..=10 => 58 + n,
                        n @ 11..=12 => 76 + n,
                        n @ 13..=24 => 170 + n,
                        _ => return None,
                    }
                });
            }
        }
    }
    // Без Ctrl, Alt или Shift клавиша перестала бы печатать.
    code.filter(|_| mods != Mods::default()).map(|code| Hotkey { code, mods })
}

#[cfg(test)]
#[path = "typist_tests.rs"]
mod tests;
