//! Рабочий стол понарошку: поле ввода, те же раскладки и переключатель, который
//! срабатывает не сразу. Всё идёт по часам теста, поэтому порядок и паузы видны точно.

use super::*;
use crate::app::layouts::{Names, KEY_SPACE};
use smart_keys::corrector::SmartCorrector;
use smart_keys::lexicon::Lexicon;
use smart_keys::model::Params;

const SHIFT: u16 = 42;
const CTRL: u16 = 29;
const ENTER: u16 = 28;
const ALT: u16 = 56;
const LOGO: u16 = 125;
const CAPS: u16 = 58;
const LEFT: u16 = 105;
const EN: usize = 0;
const RU: usize = 1;

fn keymaps() -> Vec<String> {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let names = Names { layout: "us,ru".into(), variant: ",".into(), ..Names::default() };
    vec![TEXT.get_or_init(|| names.keymap().unwrap()).clone()]
}

struct Screen {
    keys: Layouts,
    text: String,
    down: Bits,
    now: u64,
    /// Через сколько срабатывает переключатель раскладки. `None` — не срабатывает.
    switching: Option<u64>,
    switch_at: Option<(u64, usize)>,
    told: Vec<FromKeyboard>,
    /// Что и когда произошло с текстом: `т` — буква, `_` — пробел, `<` — стирание, `⏎` — Enter.
    log: Vec<(u64, char)>,
    /// Когда приходило то, что меняет текст: нажатия, а ещё отпускания Shift.
    events: Vec<u64>,
}

impl Host for Screen {
    fn key(&mut self, code: u16, value: i32) {
        if value == 2 {
            return;
        }
        assert!(self.down.set(code, value == 1), "клавиша {code}: второй раз подряд {value}");
        let (sym, ch) = self.keys.look(code);
        let mods = self.keys.mods();
        self.keys.follow(code, value == 1);
        if value == 1 || is_modifier(sym) {
            self.events.push(self.now);
        }
        if value == 0 || mods.ctrl || mods.alt || mods.logo || is_modifier(sym) {
            return;
        }
        let what = match (sym, ch) {
            (sym::BACKSPACE, _) => {
                self.text.pop();
                '<'
            }
            (sym::RETURN, _) => {
                self.text.push(if mods.shift { '↵' } else { '\n' });
                '⏎'
            }
            (_, Some(ch)) => {
                self.text.push(ch);
                if ch == ' ' { '_' } else { 'т' }
            }
            _ => return,
        };
        self.log.push((self.now, what));
    }

    fn tell(&mut self, message: FromKeyboard) {
        if let (FromKeyboard::SetLayout(index), Some(delay)) = (&message, self.switching) {
            self.switch_at = Some((self.now + delay, *index));
        }
        self.told.push(message);
    }
}

struct Desk {
    typist: Typist,
    screen: Screen,
}

impl Desk {
    fn new(app: Option<&str>, layout: usize) -> Self {
        let mut ru = Lexicon::new(Lang::Ru, Params::default());
        for w in ["привет", "сегодня", "погода", "хорошая", "скинь", "как", "дела", "вчера", "проверка"] {
            ru.add_word(w, 100_000);
        }
        let mut en = Lexicon::new(Lang::En, Params::default());
        for w in ["hello", "world", "the", "make"] {
            en.add_word(w, 100_000);
        }
        let typist = Typist::new(TypingEngine::new(SmartCorrector::new(ru, en), AppConfig::default()));
        let screen = Screen {
            keys: Layouts::new(&keymaps(), layout, [].into_iter()),
            text: String::new(),
            down: Bits::EMPTY,
            now: 1000,
            switching: Some(3),
            switch_at: None,
            told: Vec::new(),
            log: Vec::new(),
            events: Vec::new(),
        };
        let mut desk = Self { typist, screen };
        desk.news(ToKeyboard::Keymap { keymaps: keymaps(), current: layout, can_switch: true });
        desk.focus(1, app);
        desk
    }

    fn news(&mut self, message: ToKeyboard) {
        let now = self.screen.now;
        self.typist.on_message(&mut self.screen, message, now);
        self.typist.pump(&mut self.screen, now);
    }

    fn focus(&mut self, window: u64, app: Option<&str>) {
        self.news(ToKeyboard::Focus(Focus { window, app: app.map(str::to_string), ..Focus::default() }));
    }

    fn event(&mut self, code: u16, value: i32) {
        let now = self.screen.now;
        self.typist.on_key(&mut self.screen, Key { code, value, at: now }, now);
        self.typist.pump(&mut self.screen, now);
    }

    fn wait(&mut self, ms: u64) {
        for _ in 0..ms {
            self.screen.now += 1;
            if let Some((_, index)) = self.screen.switch_at.filter(|(at, _)| *at <= self.screen.now) {
                self.screen.switch_at = None;
                self.screen.keys.set_current(index);
                self.news(ToKeyboard::Layout(index));
            }
            let now = self.screen.now;
            self.typist.pump(&mut self.screen, now);
        }
    }

    fn tap(&mut self, code: u16) {
        self.event(code, 1);
        self.event(code, 0);
    }

    /// Набирает клавишами, на которых эти символы стоят в раскладке `layout`.
    fn keys(&mut self, text: &str, layout: usize, pause: u64) {
        for ch in text.chars() {
            let stroke = match ch {
                '\n' => Stroke { code: ENTER, shift: None, level3: None },
                _ => Layouts::new(&keymaps(), 0, [].into_iter()).strokes_for(layout, &ch.to_string()).unwrap()[0],
            };
            stroke.shift.into_iter().for_each(|c| self.event(c, 1));
            self.tap(stroke.code);
            stroke.shift.into_iter().for_each(|c| self.event(c, 0));
            self.wait(pause);
        }
    }

    /// Всё допечатано, и ни одна клавиша не осталась нажатой.
    fn text(&mut self) -> &str {
        self.wait(1500);
        assert!(!self.typist.is_busy());
        assert!(self.screen.down.is_empty(), "залипли: {:?}", self.screen.down.iter().collect::<Vec<_>>());
        &self.screen.text
    }

    /// Между такими соседями должна быть пауза подольше.
    fn expect_step_between(&self, neighbours: impl Fn(char, char) -> bool) {
        for pair in self.screen.log.windows(2) {
            let ((before, a), (after, b)) = (pair[0], pair[1]);
            assert!(!neighbours(a, b) || after - before >= STEP_MS, "{a} и {b} через {} мс", after - before);
        }
    }

    fn told(&self, what: impl Fn(&FromKeyboard) -> bool) -> bool {
        self.screen.told.iter().any(what)
    }
}

const PAD: Option<&str> = Some("pad");
const TERMINAL: Option<&str> = Some("xterm");

#[test]
fn typos_are_fixed_at_any_speed() {
    for app in [PAD, TERMINAL] {
        for pause in [0, 4, 30] {
            let mut desk = Desk::new(app, RU);
            desk.keys("Скинь Првиет, првиет\nсеглдня как дела ", RU, pause);
            assert_eq!(desk.text(), "Скинь Привет, привет\nсегодня как дела ", "{app:?}, пауза {pause}");
        }
    }
}

#[test]
fn wrong_layout_is_switched_before_anything_is_erased() {
    for (app, pause) in [(PAD, 30), (PAD, 0), (TERMINAL, 0), (TERMINAL, 30)] {
        let mut desk = Desk::new(app, EN);
        desk.screen.switching = Some(40);
        desk.keys("ghbdtn rfr ltkf ", EN, pause);
        assert_eq!(desk.text(), "привет как дела ", "{app:?}, пауза {pause}");
        assert_eq!(desk.screen.keys.current(), RU);
    }
}

#[test]
fn the_input_service_gets_every_letter_before_the_layout_changes() {
    let mut desk = Desk::new(PAD, EN);
    desk.keys("ghbdtn ", EN, 0);
    let last_letter = desk.screen.now;
    while !desk.told(|m| matches!(m, FromKeyboard::SetLayout(RU))) {
        desk.wait(1);
    }
    assert_eq!(desk.screen.now - last_letter, STEP_MS, "иначе буква пропала бы, а стёрлось бы лишнее");
    while desk.screen.keys.current() != RU {
        desk.wait(1);
    }
    let switched = desk.screen.now;
    assert_eq!(desk.text(), "привет ");
    let first = desk.screen.events.iter().find(|at| **at > last_letter).unwrap();
    assert_eq!(first - switched, SERVICE_GAP_MS);
}

#[test]
fn a_word_stays_when_the_layout_does_not_switch() {
    let mut desk = Desk::new(PAD, EN);
    desk.screen.switching = None;
    desk.keys("ghbdtn rfr ", EN, 0);
    assert_eq!(desk.text(), "ghbdtn rfr ");
    let asked: Vec<usize> =
        desk.screen.told.iter().filter_map(|m| if let FromKeyboard::SetLayout(i) = m { Some(*i) } else { None }).collect();
    assert_eq!(asked[..2], [RU, EN], "просили и отменили");
}

#[test]
fn layout_returns_when_the_person_does_not_want_it_switched() {
    let mut desk = Desk::new(PAD, EN);
    let config = AppConfig { switch_system_layout: false, ..AppConfig::default() };
    desk.news(ToKeyboard::Config(Box::new(config)));
    desk.keys("ghbdtn ", EN, 0);
    while !desk.told(|m| matches!(m, FromKeyboard::SetLayout(EN))) {
        desk.wait(1);
    }
    let last_letter = desk.screen.log.last().unwrap().0;
    assert_eq!(desk.screen.now - last_letter, STEP_MS, "последняя буква успела дойти");
    assert_eq!(desk.text(), "привет ");
    assert_eq!(desk.screen.keys.current(), EN);
}

#[test]
fn undo_brings_back_the_word_and_the_layout() {
    let mut desk = Desk::new(PAD, EN);
    desk.keys("ghbdtn ", EN, 10);
    assert_eq!(desk.text(), "привет ");
    desk.tap(KEY_BACKSPACE);
    assert_eq!(desk.text(), "ghbdtn ");
    assert_eq!(desk.screen.keys.current(), EN);
    desk.tap(KEY_BACKSPACE);
    assert_eq!(desk.text(), "ghbdtn", "второй Backspace — обычный");
}

#[test]
fn shift_enter_stays_shift_enter() {
    for app in [PAD, TERMINAL] {
        let mut desk = Desk::new(app, RU);
        desk.keys("скинь првиет", RU, 10);
        desk.event(SHIFT, 1);
        desk.event(ENTER, 1);
        desk.event(ENTER, 0);
        desk.event(SHIFT, 0);
        assert_eq!(desk.text(), "скинь привет↵");
    }
}

#[test]
fn keys_still_held_by_the_person_do_not_stick() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("скинь првие", RU, 10);
    // «т» и пробел внахлёст, дальше Shift и заглавная — всё, пока идёт замена.
    let (t, space) = (49, KEY_SPACE);
    desk.event(t, 1);
    desk.event(space, 1);
    desk.event(t, 0);
    desk.event(SHIFT, 1);
    desk.event(space, 0);
    desk.keys("Как", RU, 0);
    desk.wait(200);
    desk.event(SHIFT, 0);
    assert_eq!(desk.text().to_lowercase(), "скинь привет как");
}

#[test]
fn caps_lock_is_respected() {
    let mut desk = Desk::new(PAD, EN);
    desk.tap(CAPS);
    small_letters_under_caps_lock(&mut desk);
}

/// Caps Lock включён, а Shift зажат — получаются строчные. Замена должна быть такой же.
fn small_letters_under_caps_lock(desk: &mut Desk) {
    desk.event(SHIFT, 1);
    desk.keys("ghbdtn", EN, 10);
    desk.event(SHIFT, 0);
    desk.tap(KEY_SPACE);
    assert_eq!(desk.text(), "привет ");
}

#[test]
fn terminals_get_text_erasing_and_enter_apart() {
    for (service, pause) in [(true, 0), (true, 30), (false, 0), (false, 30)] {
        let mut desk = Desk::new(TERMINAL, RU);
        desk.news(ToKeyboard::InputService(service));
        desk.keys("скинь првиет\n", RU, pause);
        assert_eq!(desk.text(), "скинь привет\n");
        desk.expect_step_between(|a, b| a != b && (!"т_".contains(a) || !"т_".contains(b)));
    }
}

#[test]
fn a_letter_does_not_overtake_what_the_input_service_gives_back() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("скинь првиет ", RU, 30);
    desk.keys("как дела ", RU, 0);
    assert_eq!(desk.text(), "скинь привет как дела ");
    desk.expect_step_between(|a, b| a != 'т' && b == 'т');
}

#[test]
fn ordinary_typing_is_never_delayed() {
    let mut desk = Desk::new(TERMINAL, RU);
    for i in 0..5 {
        let now = desk.screen.now;
        desk.keys("да", RU, 0);
        desk.tap(KEY_BACKSPACE);
        desk.tap(ENTER);
        assert_eq!(desk.screen.now, now);
        assert_eq!(desk.screen.log.len(), 4 * (i + 1), "нажатие человека застряло в очереди");
    }
}

#[test]
fn our_keys_keep_their_distance() {
    for (service, gap) in [(true, SERVICE_GAP_MS), (false, GAP_MS)] {
        let mut desk = Desk::new(PAD, EN);
        desk.news(ToKeyboard::InputService(service));
        let start = desk.screen.now;
        desk.keys("Ghbdtn rfr Ltkf ghbdtn rfr ltkf ", EN, 0);
        assert_eq!(desk.text(), "Привет как Дела привет как дела ");
        // Первое слово прошло само, остальное — через нас: и замена, и то, что ждало в очереди.
        let ours: Vec<u64> = desk.screen.events.iter().copied().filter(|at| *at > start).collect();
        assert_eq!(ours.len(), 6 + 9 + 27, "стереть, напечатать заново и отдать остальное");
        assert!(ours.windows(2).all(|pair| pair[1] >= pair[0] + gap), "{ours:?}");
    }
}

#[test]
fn nothing_waits_longer_than_needed() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("скинь првиет", RU, 20);
    let start = desk.screen.now;
    desk.event(KEY_SPACE, 1);
    while desk.typist.is_busy() {
        desk.wait(1);
    }
    let last = desk.screen.now;
    // Четыре буквы стёрли, четыре напечатали, и пробел. Первая буква не должна обогнать стирание.
    assert_eq!(last - start, 7 * SERVICE_GAP_MS + STEP_MS);
    // Пробел отпускают сразу, а следующую букву нажимают через миллисекунду после него.
    desk.event(KEY_SPACE, 0);
    assert!(!desk.screen.down.has(KEY_SPACE), "отпускание ждать незачем");
    desk.wait(1);
    desk.tap(37);
    assert!(desk.typist.is_busy());
    desk.wait(last + STEP_MS - desk.screen.now);
    assert!(!desk.typist.is_busy());
    assert_eq!(desk.text(), "скинь привет л");
}

#[test]
fn a_replacement_can_be_interrupted_at_any_moment() {
    let whole = {
        let mut desk = Desk::new(PAD, EN);
        desk.keys("Ghbdtn ", EN, 0);
        desk.text();
        desk.screen.events.last().unwrap() - 1000
    };
    for moment in 0..=whole {
        let mut desk = Desk::new(PAD, EN);
        desk.keys("Ghbdtn", EN, 0);
        desk.event(SHIFT, 1);
        desk.event(KEY_SPACE, 1);
        desk.wait(moment);
        desk.focus(2, PAD);
        assert!(desk.screen.down.has(SHIFT), "{moment} мс: человек всё ещё держит Shift");
        desk.event(KEY_SPACE, 0);
        desk.event(SHIFT, 0);
        desk.text();
    }
}

#[test]
fn moving_the_caret_forgets_the_word() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("први", RU, 10);
    desk.typist.on_click();
    desk.keys("ет ", RU, 10);
    assert_eq!(desk.text(), "првиет ");
    for (hold, key) in [(None, LEFT), (Some(CTRL), 47), (Some(ALT), 15), (Some(LOGO), 20)] {
        desk.keys("први", RU, 10);
        hold.into_iter().for_each(|h| desk.event(h, 1));
        desk.tap(key);
        hold.into_iter().for_each(|h| desk.event(h, 0));
        desk.screen.text.clear();
        desk.keys("ет ", RU, 10);
        assert_eq!(desk.text(), "ет ", "клавиша {key}");
    }
}

#[test]
fn copying_and_switching_layout_keep_the_word() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("први", RU, 10);
    for (hold, key) in [(CTRL, 46), (CTRL, 31), (LOGO, KEY_SPACE)] {
        desk.event(hold, 1);
        desk.tap(key);
        desk.event(hold, 0);
    }
    desk.keys("ет ", RU, 10);
    assert_eq!(desk.text(), "привет ");
    // А в терминале Ctrl+C бросает начатую строку.
    let mut desk = Desk::new(TERMINAL, RU);
    desk.keys("први", RU, 10);
    desk.event(CTRL, 1);
    desk.tap(46);
    desk.event(CTRL, 0);
    desk.keys("ет ", RU, 10);
    assert_eq!(desk.text(), "првиет ");
}

#[test]
fn a_held_key_is_not_text() {
    let mut desk = Desk::new(PAD, RU);
    desk.keys("скинь првие", RU, 10);
    desk.event(49, 1);
    desk.wait(600);
    desk.event(49, 2);
    desk.event(49, 0);
    desk.tap(KEY_SPACE);
    assert_eq!(desk.text(), "скинь првиет ");
}

#[test]
fn hotkey_pauses_and_types_nothing() {
    let mut desk = Desk::new(PAD, RU);
    let toggle = |desk: &mut Desk| {
        desk.event(CTRL, 1);
        desk.event(ALT, 1);
        desk.event(25, 1);
        desk.event(25, 2);
        assert!(!desk.screen.down.has(25), "программа увидела горячую клавишу");
        desk.event(25, 0);
        desk.event(ALT, 0);
        desk.event(CTRL, 0);
        desk.typist.report(&mut desk.screen, 0);
    };
    toggle(&mut desk);
    assert!(desk.told(|m| matches!(m, FromKeyboard::Save(c) if !c.enabled)));
    assert!(desk.told(|m| matches!(m, FromKeyboard::Status(s) if !s.on)));
    desk.keys("првиет ", RU, 10);
    assert_eq!(desk.text(), "првиет ");
    toggle(&mut desk);
    desk.keys("првиет ", RU, 10);
    assert_eq!(desk.text(), "првиет привет ");
}

#[test]
fn hotkeys_are_read_like_in_the_window() {
    let code = |text: &str| parse_hotkey(text, |_| None).map(|h| h.code);
    assert_eq!(code("Ctrl+Alt+P"), Some(25));
    assert_eq!(code(" ctrl + F12 "), Some(88));
    assert_eq!(code("Win+Shift+0"), Some(11));
    assert_eq!(code("P"), None, "клавиша перестала бы печатать");
    assert_eq!((code(""), code("Ctrl+"), code("Ctrl+Ж"), code("Ctrl+F99")), (None, None, None, None));
    // В раскладке Дворака «P» стоит в другом месте.
    assert_eq!(parse_hotkey("Ctrl+P", |_| Some(19)).unwrap().code, 19);
}

#[test]
fn timed_pause_ends_by_itself() {
    let mut desk = Desk::new(PAD, RU);
    desk.news(ToKeyboard::Command(r#"{"cmd":"pause","minutes":1}"#.into()));
    desk.keys("првиет ", RU, 0);
    assert_eq!(desk.text(), "првиет ");
    desk.wait(60_000);
    desk.keys("првиет ", RU, 0);
    assert_eq!(desk.text(), "првиет привет ");
}

#[test]
fn unknown_program_may_be_asking_for_a_password() {
    let mut desk = Desk::new(None, RU);
    desk.keys("првиет\n", RU, 10);
    assert_eq!(desk.text(), "првиет\n", "одно слово и Enter не трогаем");
    desk.keys("скинь првиет\nпрвиет\n", RU, 10);
    assert_eq!(desk.text(), "првиет\nскинь привет\nпрвиет\n");
}

#[test]
fn private_fields_and_games_are_left_alone() {
    let mut desk = Desk::new(PAD, RU);
    let mut focus = Focus { window: 1, app: Some("pad".into()), fullscreen: false, private: true };
    desk.news(ToKeyboard::Focus(focus.clone()));
    desk.keys("скинь првиет ", RU, 10);
    (focus.private, focus.fullscreen) = (false, true);
    desk.news(ToKeyboard::Focus(focus.clone()));
    desk.keys("скинь првиет ", RU, 10);
    assert_eq!(desk.text(), "скинь првиет скинь првиет ");
    // Браузер на весь экран — не игра.
    focus.app = Some("firefox".into());
    desk.news(ToKeyboard::Focus(focus));
    desk.screen.text.clear();
    desk.keys("скинь првиет ", RU, 10);
    assert_eq!(desk.text(), "скинь привет ");
}

#[test]
fn windows_of_the_desktop_and_password_questions_are_left_alone() {
    for name in [
        "krunner", "org.kde.krunner", "plasmashell", "org.kde.plasmashell", "org.kde.plasma.emojier", "org.kde.kwalletd6",
        "ksecretd", "polkit-kde-authentication-agent-1", "org.kde.polkit-kde-authentication-agent-1", "hyprpolkitagent",
        "lxqt-policykit-agent", "org.kde.ksshaskpass", "pinentry-qt", "pinentry-gtk-2",
    ] {
        let mut desk = Desk::new(Some(name), EN);
        desk.keys("ghbdtn\n", EN, 10);
        assert_eq!(desk.text(), "ghbdtn\n", "{name}");
    }
    for name in ["org.kde.kate", "org.kde.plasma-systemmonitor", "systemsettings", "python3.13", "pad"] {
        assert!(!is_private(name), "{name}");
    }
}

#[test]
fn password_fields_are_left_alone_until_the_person_leaves() {
    let mut desk = Desk::new(Some("pad"), 1);
    // Окно с полем пароля: сначала о себе сказало поле, потом рабочий стол об окне.
    desk.news(ToKeyboard::Password(true));
    desk.focus(2, Some("settings"));
    desk.keys("првиет ", 1, 5);
    assert_eq!(desk.text(), "првиет ");
    // Окно закрылось, ничего больше не сказав.
    desk.wait(1000);
    desk.focus(1, Some("pad"));
    desk.keys("првиет ", 1, 5);
    assert_eq!(desk.text(), "првиет привет ");
}

#[test]
fn another_window_does_not_get_the_rest_of_a_replacement() {
    let mut desk = Desk::new(TERMINAL, RU);
    desk.keys("скинь првиет", RU, 0);
    desk.event(SHIFT, 1);
    desk.event(ENTER, 1);
    desk.focus(2, PAD);
    desk.screen.text.clear();
    desk.event(ENTER, 0);
    desk.event(SHIFT, 0);
    desk.keys("как", RU, 0);
    assert_eq!(desk.text(), "как");
}

#[test]
fn giving_the_keyboard_back_releases_everything() {
    let mut desk = Desk::new(TERMINAL, RU);
    desk.keys("скинь првиет", RU, 0);
    desk.event(SHIFT, 1);
    desk.event(ENTER, 1);
    desk.typist.rest(&mut desk.screen);
    assert!(desk.screen.down.is_empty() && !desk.typist.is_busy());
    desk.event(SHIFT, 0);
    desk.event(ENTER, 0);
    assert!(desk.text().starts_with("скинь првие"));
}

#[test]
fn a_new_keymap_keeps_caps_lock() {
    let mut desk = Desk::new(PAD, RU);
    desk.typist.on_led(1, true);
    desk.screen.keys.follow(CAPS, true);
    desk.screen.keys.follow(CAPS, false);
    desk.news(ToKeyboard::Keymap { keymaps: keymaps(), current: EN, can_switch: true });
    desk.screen.keys.set_current(EN);
    small_letters_under_caps_lock(&mut desk);
}

#[test]
fn settings_window_hears_about_changes_only_while_open() {
    let mut desk = Desk::new(PAD, RU);
    desk.typist.report(&mut desk.screen, 0);
    assert!(!desk.told(|m| matches!(m, FromKeyboard::Panel(_))));
    desk.news(ToKeyboard::PanelOpen(true));
    desk.keys("сеглдня ", RU, 0);
    desk.text();
    desk.typist.report(&mut desk.screen, 0);
    assert!(desk.told(|m| matches!(m, FromKeyboard::Panel(s) if s.contains("сеглдня") && s.contains("\"last_app\":\"pad\""))));
    let count = desk.screen.told.len();
    desk.typist.report(&mut desk.screen, 0);
    assert_eq!(desk.screen.told.len(), count, "ничего не изменилось — молчим");
}
