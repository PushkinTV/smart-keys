//! Очередь на отправку для терминалов, редакторов и браузеров: замена и нажатия, сделанные,
//! пока она печатается.
//!
//! В обычной программе замена печатается прямо из перехватчика, вся сразу. Терминал же
//! читает всё, что накопилось, одним куском: стирание вперемешку с буквами он может
//! разобрать неверно, а Enter сразу после текста принять за перенос строки из вставки. А у
//! некоторых браузеров буква, нажатая вплотную к пробелу, его обгоняет. Поэтому туда замена
//! идёт частями с паузами. Ждать прямо в перехватчике нельзя: пока он не ответил, macOS не
//! отдаёт программам вообще ничего, и части всё равно слиплись бы.

use std::collections::VecDeque;

pub const STEP_MS: u64 = 25;
/// Если отправленное не дошло за это время, оно уже не дойдёт.
pub const LOST_MS: u64 = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Text,
    /// Пробел. Второй пробел подряд macOS сама превращает в точку, а что стоит перед курсором,
    /// редакторы вроде VS Code сообщают ей с опозданием: если после слова нет паузы, она может
    /// решить, что там ещё прошлый пробел. Случай редкий, пауза здесь для страховки.
    Space,
    Erase,
    Enter,
}

/// Где в замене нужны паузы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pauses {
    /// Нигде: она уходит вся сразу, мимо очереди.
    Nowhere,
    /// Между текстом, стиранием и Enter.
    BetweenKinds,
    /// Между всеми нажатиями.
    Everywhere,
}

pub enum Item<E> {
    /// Шаг замены и программа, в которой она началась.
    Own { events: Vec<E>, target: i32, kind: Kind },
    /// Нажатие человека, которое ждёт своей очереди. Без вида — отпускание или Shift: сами
    /// по себе они ничего не вводят.
    Held(E, Option<Kind>),
}

pub enum Next<E> {
    Own(Vec<E>, Kind),
    Held(E, Option<Kind>),
    /// Спросить снова через столько миллисекунд.
    Wait(u64),
    Idle,
}

pub struct Outbox<E> {
    pub queue: VecDeque<Item<E>>,
    pauses: Pauses,
    /// Что и когда прошло последним, и наше ли это.
    last: Kind,
    last_ms: u64,
    last_is_own: bool,
    /// Отправленное, которое ещё не вернулось через перехватчик, — под номерами.
    flying: VecDeque<(u32, E)>,
    sent: u32,
    sent_ms: u64,
    /// События до этого номера уже отправлены другим путём: сами они больше не нужны.
    recalled: u32,
}

impl<E> Default for Outbox<E> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            pauses: Pauses::BetweenKinds,
            last: Kind::Text,
            last_ms: 0,
            last_is_own: false,
            flying: VecDeque::new(),
            sent: 0,
            sent_ms: 0,
            recalled: 0,
        }
    }
}

/// Номера идут по кругу, поэтому сравнивать их напрямую нельзя.
fn not_after(a: u32, b: u32) -> bool {
    b.wrapping_sub(a) as i32 >= 0
}

impl<E> Outbox<E> {
    /// Запоминает событие, которое сейчас уйдёт, и даёт ему номер.
    pub fn fly(&mut self, event: E, now: u64) -> &(u32, E) {
        self.sent = self.sent.wrapping_add(1);
        self.sent_ms = now;
        self.flying.push_back((self.sent, event));
        &self.flying[self.flying.len() - 1]
    }

    /// Событие дошло до перехватчика: значит, и до программы осталось чуть-чуть. `false` —
    /// его уже отправили другим путём, дальше не пускать.
    pub fn on_passed(&mut self, number: u32, now: u64) -> bool {
        while self.flying.front().is_some_and(|(n, _)| not_after(*n, number)) {
            self.flying.pop_front();
        }
        self.sent_ms = now;
        self.last_ms = now;
        !not_after(number, self.recalled)
    }

    fn in_flight(&mut self, now: u64) -> bool {
        if now.saturating_sub(self.sent_ms) > LOST_MS {
            self.flying.clear();
        }
        !self.flying.is_empty()
    }

    /// Отдаёт по порядку всё, что ещё не дошло до программы: ждать больше нельзя.
    pub fn recall(&mut self, front: i32) -> Vec<E> {
        self.recalled = self.sent;
        let mut all: Vec<E> = self.flying.drain(..).map(|(_, event)| event).collect();
        for item in self.queue.drain(..) {
            match item {
                Item::Own { events, target, .. } if target == front => all.extend(events),
                Item::Own { .. } => {}
                Item::Held(event, _) => all.push(event),
            }
        }
        all
    }

    pub fn note(&mut self, kind: Option<Kind>, own: bool, now: u64) {
        if let Some(kind) = kind {
            // Букве после пробела ждать нечего.
            let last = if kind == Kind::Space { Kind::Text } else { kind };
            (self.last, self.last_ms, self.last_is_own) = (last, now, own);
        }
    }

    /// Сколько ещё ждать, если нажатие идёт слишком скоро после прошлого.
    fn too_soon(&self, kind: Option<Kind>, now: u64) -> u64 {
        match kind {
            Some(kind) if kind != self.last || self.pauses == Pauses::Everywhere => {
                (self.last_ms + STEP_MS).saturating_sub(now)
            }
            _ => 0,
        }
    }

    /// Новое нажатие должно подождать.
    pub fn is_busy(&mut self, kind: Option<Kind>, now: u64) -> bool {
        !self.queue.is_empty()
            || self.in_flight(now)
            || (self.last_is_own && self.too_soon(kind, now) > 0)
    }

    /// Ставит замену впереди нажатий, которые уже ждут.
    pub fn put_first(&mut self, steps: Vec<(Vec<E>, Kind)>, target: i32, pauses: Pauses) {
        self.pauses = pauses;
        for (events, kind) in steps.into_iter().rev().filter(|(events, _)| !events.is_empty()) {
            self.queue.push_front(Item::Own { events, target, kind });
        }
    }

    pub fn next(&mut self, now: u64, front: i32) -> Next<E> {
        if self.queue.is_empty() {
            return Next::Idle;
        }
        if self.in_flight(now) {
            return Next::Wait(LOST_MS);
        }
        // Открылась другая программа: остаток замены предназначен не ей.
        while matches!(self.queue.front(), Some(Item::Own { target, .. }) if *target != front) {
            self.queue.pop_front();
        }
        let kind = match self.queue.front() {
            None => return Next::Idle,
            Some(Item::Own { kind, .. }) => Some(*kind),
            Some(Item::Held(_, kind)) => *kind,
        };
        let wait = self.too_soon(kind, now);
        if wait > 0 {
            return Next::Wait(wait);
        }
        match self.queue.pop_front() {
            Some(Item::Own { events, kind, .. }) => Next::Own(events, kind),
            Some(Item::Held(event, kind)) => Next::Held(event, kind),
            None => Next::Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: Option<Kind> = Some(Kind::Text);
    const ERASE: Option<Kind> = Some(Kind::Erase);

    fn replacement(out: &mut Outbox<char>, kinds: &[Kind], target: i32) {
        out.put_first(kinds.iter().map(|k| (vec!['x'], *k)).collect(), target, Pauses::BetweenKinds);
    }

    /// Отправляет, что можно, и сообщает, что это было. Отправленное доходит сразу.
    fn step(out: &mut Outbox<char>, now: u64) -> &'static str {
        let kind = match out.next(now, 1) {
            Next::Idle => return "пусто",
            Next::Wait(_) => return "ждём",
            Next::Own(_, kind) => Some(kind),
            Next::Held(_, kind) => kind,
        };
        out.note(kind, true, now);
        let number = out.fly('x', now).0;
        assert!(out.on_passed(number, now));
        match kind {
            Some(Kind::Text) => "текст",
            Some(Kind::Space) => "пробел",
            Some(Kind::Erase) => "стереть",
            Some(Kind::Enter) => "Enter",
            None => "отпускание",
        }
    }

    #[test]
    fn letters_erasing_and_enter_go_apart() {
        let mut out = Outbox::default();
        out.note(TEXT, false, 1000);
        replacement(&mut out, &[Kind::Erase, Kind::Text, Kind::Enter], 1);
        assert_eq!(step(&mut out, 1004), "ждём", "буква только что ушла, стирать рано");
        assert_eq!(step(&mut out, 1025), "стереть");
        assert_eq!(step(&mut out, 1026), "ждём");
        assert_eq!(step(&mut out, 1050), "текст");
        assert_eq!(step(&mut out, 1051), "ждём");
        assert_eq!(step(&mut out, 1075), "Enter");
        assert_eq!(step(&mut out, 1075), "пусто");
    }

    #[test]
    fn keys_pressed_meanwhile_wait_for_their_turn() {
        let mut out = Outbox::default();
        assert!(!out.is_busy(TEXT, 1000));
        replacement(&mut out, &[Kind::Text], 1);
        assert!(out.is_busy(TEXT, 1000), "замена ещё не напечатана");
        for (key, kind) in [('a', TEXT), ('\u{8}', ERASE), ('\n', Some(Kind::Enter))] {
            out.queue.push_back(Item::Held(key, kind));
        }
        assert_eq!((step(&mut out, 1000), step(&mut out, 1000)), ("текст", "текст"), "буква после букв не ждёт");
        assert_eq!((step(&mut out, 1001), step(&mut out, 1030)), ("ждём", "стереть"));
        assert_eq!((step(&mut out, 1031), step(&mut out, 1060)), ("ждём", "Enter"));
        assert!(out.is_busy(TEXT, 1061), "сразу после нашего Enter");
        assert!(!out.is_busy(TEXT, 1090));
        // Своё человек набирает как хочет.
        out.note(TEXT, false, 2000);
        assert!(!out.is_busy(ERASE, 2001));
    }

    #[test]
    fn space_waits_for_the_word_before_it() {
        let mut out = Outbox::default();
        replacement(&mut out, &[Kind::Text, Kind::Space], 1);
        out.queue.push_back(Item::Held('и', TEXT));
        out.queue.push_back(Item::Held(' ', Some(Kind::Space)));
        assert_eq!((step(&mut out, 1000), step(&mut out, 1001)), ("текст", "ждём"));
        assert_eq!((step(&mut out, 1025), step(&mut out, 1025)), ("пробел", "текст"), "букве ждать нечего");
        assert_eq!((step(&mut out, 1026), step(&mut out, 1050)), ("ждём", "пробел"));
    }

    #[test]
    fn some_browsers_need_every_key_apart() {
        let mut out = Outbox::default();
        out.put_first(vec![(vec!['x'], Kind::Text), (vec![' '], Kind::Text)], 1, Pauses::Everywhere);
        out.queue.push_back(Item::Held('к', TEXT));
        out.queue.push_back(Item::Held('^', None));
        assert_eq!((step(&mut out, 1000), step(&mut out, 1001)), ("текст", "ждём"));
        assert_eq!((step(&mut out, 1025), step(&mut out, 1026)), ("текст", "ждём"));
        assert_eq!((step(&mut out, 1050), step(&mut out, 1050)), ("текст", "отпускание"));
        assert!(out.is_busy(TEXT, 1051), "следующую букву тоже придержим");
        assert!(!out.is_busy(TEXT, 1080));
    }

    #[test]
    fn next_part_waits_until_the_previous_has_arrived() {
        let mut out = Outbox::default();
        replacement(&mut out, &[Kind::Erase, Kind::Text], 1);
        assert!(matches!(out.next(1000, 1), Next::Own(_, Kind::Erase)));
        out.note(ERASE, true, 1000);
        let number = out.fly('x', 1000).0;
        assert_eq!(step(&mut out, 1100), "ждём", "macOS занята, стирание ещё в пути");
        out.on_passed(number, 1100);
        assert_eq!(step(&mut out, 1101), "ждём", "пауза считается от прибытия");
        assert_eq!(step(&mut out, 1125), "текст");
    }

    #[test]
    fn replacement_does_not_follow_into_another_program() {
        let mut out = Outbox::default();
        replacement(&mut out, &[Kind::Erase, Kind::Text], 2);
        out.queue.push_back(Item::Held('a', TEXT));
        assert_eq!(step(&mut out, 1000), "текст", "осталось только нажатие человека");
        assert_eq!(step(&mut out, 1000), "пусто");
    }

    #[test]
    fn lost_events_do_not_block_the_keyboard() {
        let mut out = Outbox::default();
        out.fly('x', 1000);
        assert!(out.is_busy(TEXT, 1100));
        assert!(!out.is_busy(TEXT, 1000 + LOST_MS + 1));
    }

    #[test]
    fn click_takes_everything_that_is_still_on_the_way() {
        let mut out = Outbox::default();
        let passed = out.fly('1', 1000).0;
        let late = ['2', '3'].map(|event| out.fly(event, 1000).0);
        assert!(out.on_passed(passed, 1001));
        out.put_first(vec![(vec!['4', '5'], Kind::Text)], 1, Pauses::BetweenKinds);
        out.put_first(vec![(vec!['ч'], Kind::Text)], 2, Pauses::BetweenKinds);
        out.queue.push_back(Item::Held('6', TEXT));
        assert_eq!(out.recall(1), ['2', '3', '4', '5', '6']);
        assert!(!out.is_busy(TEXT, 1100), "ждать больше нечего");
        assert_eq!(late.map(|n| out.on_passed(n, 1002)), [false, false], "второй раз они не нужны");
        let next = out.fly('7', 1003).0;
        assert!(out.on_passed(next, 1004));
    }

    #[test]
    fn numbers_go_round() {
        let mut out = Outbox { sent: u32::MAX, recalled: u32::MAX, ..Outbox::default() };
        let number = out.fly('x', 1000).0;
        assert_eq!(number, 0);
        assert!(out.on_passed(number, 1000));
        assert!(!out.is_busy(TEXT, 1100));
    }
}
