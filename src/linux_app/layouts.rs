//! Раскладки: какой символ даёт клавиша и какой клавишей набрать символ.
//!
//! Ядро сообщает только номер клавиши. Символ из него делает рабочий стол — по
//! раскладкам, выбранным в настройках. Здесь те же раскладки разбирает та же библиотека
//! (libxkbcommon), поэтому варианты, дополнения и Caps Lock работают одинаково.

use std::collections::HashMap;
use std::path::PathBuf;

use smart_keys::keyboard_geo::Lang;
use xkbcommon::xkb;

/// Символьное имя клавиши (keysym).
pub mod sym {
    pub const SPACE: u32 = 0x20;
    pub const BACKSPACE: u32 = 0xff08;
    pub const TAB: u32 = 0xff09;
    pub const RETURN: u32 = 0xff0d;
    pub const DELETE: u32 = 0xffff;
    pub const SHIFT_L: u32 = 0xffe1;
    pub const SHIFT_R: u32 = 0xffe2;
    pub const LEVEL3_SHIFT: u32 = 0xfe03;
}

/// Клавиши главного блока, которыми можно печатать. Цифровой блок не годится: он
/// зависит от Num Lock.
const TYPING: [std::ops::RangeInclusive<u16>; 5] = [2..=13, 16..=27, 30..=41, 43..=53, 86..=86];
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_SPACE: u16 = 57;

const RU_LETTERS: &str = "абвгдежзийклмнопрстуфхцчшщъыьэюя";
const EN_LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

/// Раскладки, как они записаны в настройках: имена и варианты через запятую.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names {
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
}

impl Names {
    /// Карта клавиш текстом. Собирает её тот процесс, что на рабочем столе: в ней могут
    /// быть файлы из личной папки, а клавиатурному, с его особыми правами, лучше их не
    /// открывать.
    pub fn keymap(&self) -> Option<String> {
        let mut context = context();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(home?.join(".config")));
        if let Some(dir) = config {
            context.include_path_append(&dir.join("xkb"));
        }
        context.include_path_append_default();
        let Self { model, layout, variant, options } = self;
        let options = Some(options.clone());
        xkb::Keymap::new_from_names(&context, "evdev", model, layout, variant, options, xkb::KEYMAP_COMPILE_NO_FLAGS)
            .map(|k| k.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1))
    }
}

/// Клавиша, которой набирается символ, и что при этом держать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub code: u16,
    pub shift: Option<u16>,
    pub level3: Option<u16>,
}

/// Зажатые клавиши, с которыми нажатие — уже не текст, а команда.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
    pub shift: bool,
}

struct Map {
    keymap: xkb::Keymap,
    /// Повторяет всё, что видит рабочий стол: какие клавиши зажаты, включён ли Caps Lock.
    state: xkb::State,
    /// Черновик: узнать символ, не меняя `state`.
    scratch: xkb::State,
}

struct Layout {
    /// `None` — раскладку не удалось разобрать; место за ней остаётся, чтобы номера совпадали.
    map: Option<usize>,
    group: u32,
    lang: Option<Lang>,
}

pub struct Layouts {
    maps: Vec<Map>,
    list: Vec<Layout>,
    current: usize,
    /// Раскладки в том порядке, в каком ими пользовались: последняя — первой.
    recent: Vec<usize>,
    /// Чем набрать символ: по раскладке и включённым Caps Lock, Num Lock.
    strokes: HashMap<(usize, u32), HashMap<char, Stroke>>,
}

fn key(code: u16) -> xkb::Keycode {
    // Номера в карте клавиш больше ядерных на восемь — так повелось с X11.
    xkb::Keycode::new(code as u32 + 8)
}

fn context() -> xkb::Context {
    let mut context = xkb::Context::new(xkb::CONTEXT_NO_DEFAULT_INCLUDES | xkb::CONTEXT_NO_ENVIRONMENT_NAMES);
    context.set_log_level(xkb::LogLevel::Critical);
    context
}

fn parse(keymap: &str) -> Option<xkb::Keymap> {
    let text = keymap.trim_end_matches('\0').to_string();
    xkb::Keymap::new_from_string(&context(), text, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
}

/// Как называются раскладки в карте.
pub fn names_in(keymap: &str) -> Vec<String> {
    parse(keymap).map_or_else(Vec::new, |k| k.layouts().map(str::to_string).collect())
}

impl Layouts {
    pub fn none() -> Self {
        Self { maps: Vec::new(), list: Vec::new(), current: 0, recent: Vec::new(), strokes: HashMap::new() }
    }

    /// `down` — клавиши, которые уже зажаты: новая карта должна о них знать.
    pub fn new(keymaps: &[String], current: usize, down: impl Iterator<Item = u16> + Clone) -> Self {
        let mut out = Self { current, ..Self::none() };
        for keymap in keymaps {
            let Some(keymap) = parse(keymap) else {
                out.list.push(Layout { map: None, group: 0, lang: None });
                continue;
            };
            let mut state = xkb::State::new(&keymap);
            for code in down.clone() {
                state.update_key(key(code), xkb::KeyDirection::Down);
            }
            for group in 0..keymap.num_layouts() {
                out.list.push(Layout { map: Some(out.maps.len()), group, lang: None });
            }
            let scratch = xkb::State::new(&keymap);
            out.maps.push(Map { keymap, state, scratch });
        }
        for i in 0..out.list.len() {
            out.list[i].lang = out.language_of(i);
        }
        out.set_current(current);
        out
    }

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn set_current(&mut self, index: usize) {
        self.current = index;
        self.recent.retain(|i| *i != index);
        self.recent.insert(0, index);
        if let Some(&Layout { map: Some(map), group, .. }) = self.list.get(index) {
            select(&mut self.maps[map].state, group);
        }
    }

    /// Переносит то, что переживает смену карты: Caps Lock и порядок раскладок.
    pub fn inherit(&mut self, old: &Layouts) {
        if let Some(locked) = old.map(old.current).map(|m| m.state.serialize_mods(xkb::STATE_MODS_LOCKED)) {
            for map in &mut self.maps {
                lock(&mut map.state, !0, locked);
            }
        }
        if self.list.len() == old.list.len() {
            let now = self.current;
            self.recent = old.recent.clone();
            self.set_current(now);
        }
    }

    fn map(&self, layout: usize) -> Option<&Map> {
        self.maps.get(self.list.get(layout)?.map?)
    }

    /// Рабочий стол увидел нажатие или отпускание.
    pub fn follow(&mut self, code: u16, pressed: bool) {
        for map in &mut self.maps {
            let direction = if pressed { xkb::KeyDirection::Down } else { xkb::KeyDirection::Up };
            map.state.update_key(key(code), direction);
        }
        // Раскладку могли переключить сами клавиши, например Alt+Shift. KWin сообщит об этом
        // только после следующей буквы, а понять её надо сразу.
        if let Some(index) = self.selected().filter(|i| *i != self.current) {
            self.set_current(index);
        }
    }

    /// Раскладка, которую включили клавиши.
    fn selected(&self) -> Option<usize> {
        let map = self.list.get(self.current)?.map?;
        let group = self.maps[map].state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE);
        self.list.iter().position(|l| (l.map, l.group) == (Some(map), group))
    }

    /// Рабочий стол зажёг или погасил лампочку. По ней видно, включён ли Caps Lock или
    /// Num Lock на самом деле: их могли переключить и без нас.
    pub fn follow_led(&mut self, name: &str, on: bool) {
        let Some(layout) = self.list.get(self.current) else { return };
        let (Some(index), group) = (layout.map, layout.group) else { return };
        let modifier = if name == xkb::LED_NAME_CAPS { xkb::MOD_NAME_CAPS } else { xkb::MOD_NAME_NUM };
        let mask = mask_of(&self.maps[index].keymap, modifier);
        // Лампочке могли поручить другое — например, показывать раскладку.
        let scratch = &mut self.maps[index].scratch;
        let mut lit = |locked| {
            scratch.update_mask(0, 0, locked, 0, 0, group);
            scratch.led_name_is_active(name)
        };
        if mask == 0 || !lit(mask) || lit(0) {
            return;
        }
        for map in &mut self.maps {
            lock(&mut map.state, mask, if on { mask } else { 0 });
        }
    }

    pub fn mods(&self) -> Mods {
        let Some(map) = self.map(self.current) else { return Mods::default() };
        let on = |name: &str| map.state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
        Mods {
            ctrl: on(xkb::MOD_NAME_CTRL),
            alt: on(xkb::MOD_NAME_ALT),
            logo: on(xkb::MOD_NAME_LOGO),
            shift: on(xkb::MOD_NAME_SHIFT),
        }
    }

    /// Что даст эта клавиша, если нажать её сейчас: символьное имя и сам символ.
    pub fn look(&mut self, code: u16) -> (u32, Option<char>) {
        let Some(layout) = self.list.get(self.current) else { return (0, None) };
        let (Some(index), group) = (layout.map, layout.group) else { return (0, None) };
        let map = &mut self.maps[index];
        let part = |which| map.state.serialize_mods(which);
        let (held, latched, locked) =
            (part(xkb::STATE_MODS_DEPRESSED), part(xkb::STATE_MODS_LATCHED), part(xkb::STATE_MODS_LOCKED));
        map.scratch.update_mask(held, latched, locked, 0, 0, group);
        read(&map.scratch, code)
    }

    /// Язык раскладки — по буквам, которые ею можно набрать.
    fn language_of(&mut self, layout: usize) -> Option<Lang> {
        let types = |all: &mut Self, letters: &str| {
            letters.chars().all(|c| all.stroke(layout, 0, c).is_some_and(|s| s.level3.is_none()))
        };
        if types(self, RU_LETTERS) {
            Some(Lang::Ru)
        } else if types(self, EN_LETTERS) {
            Some(Lang::En)
        } else {
            None
        }
    }

    fn stroke(&mut self, layout: usize, locked: u32, ch: char) -> Option<Stroke> {
        if !self.strokes.contains_key(&(layout, locked)) {
            let table = self.build_strokes(layout, locked);
            self.strokes.insert((layout, locked), table);
        }
        self.strokes[&(layout, locked)].get(&ch).copied()
    }

    /// Пробует все клавиши: простой нажатием, с Shift, с третьим уровнем и с обоими.
    fn build_strokes(&mut self, layout: usize, locked: u32) -> HashMap<char, Stroke> {
        let mut table = HashMap::new();
        let Some(&Layout { map: Some(index), group, .. }) = self.list.get(layout) else { return table };
        let map = &mut self.maps[index];
        let shift = holder(map, group, &[sym::SHIFT_L, sym::SHIFT_R], [42, 54].into_iter());
        let level3 = holder(map, group, &[sym::LEVEL3_SHIFT], 1..128);
        for (with_shift, with_level3) in [(false, false), (true, false), (false, true), (true, true)] {
            let (shift, level3) = (shift.filter(|_| with_shift), level3.filter(|_| with_level3));
            if shift.is_some() != with_shift || level3.is_some() != with_level3 {
                continue;
            }
            let held = shift.map_or(0, |s| s.1) | level3.map_or(0, |l| l.1);
            map.scratch.update_mask(held, 0, locked, 0, 0, group);
            for code in TYPING.into_iter().flatten() {
                if let (_, Some(ch)) = read(&map.scratch, code) {
                    let stroke = Stroke { code, shift: shift.map(|s| s.0), level3: level3.map(|l| l.0) };
                    table.entry(ch).or_insert(stroke);
                }
            }
        }
        table
    }

    /// Нажатия, которыми текст набирается в этой раскладке при нынешнем Caps Lock.
    pub fn strokes_for(&mut self, layout: usize, text: &str) -> Option<Vec<Stroke>> {
        let locked = self.map(layout)?.state.serialize_mods(xkb::STATE_MODS_LOCKED);
        text.chars()
            .map(|ch| match ch {
                ' ' => Some(Stroke { code: KEY_SPACE, shift: None, level3: None }),
                _ => self.stroke(layout, locked, ch),
            })
            .collect()
    }

    /// Клавиша с таким именем: обычная или та, куда её перенесли в настройках.
    pub fn key_for(&mut self, wanted: u32, usual: u16) -> Option<u16> {
        std::iter::once(usual).chain(1..248).find(|code| self.look(*code).0 == wanted)
    }

    /// Клавиша, на которой в обычной латинской раскладке стоит этот символ.
    pub fn latin_key(&mut self, ch: char) -> Option<u16> {
        let layout = self.find(Lang::En)?;
        self.stroke(layout, 0, ch).filter(|s| s.shift.is_none()).map(|s| s.code)
    }

    /// Раскладка этого языка: лучше нынешняя, потом та, которой пользовались последней.
    pub fn find(&self, lang: Lang) -> Option<usize> {
        let fits = |i: &usize| self.list.get(*i).is_some_and(|l| l.lang == Some(lang));
        self.recent.iter().copied().find(fits).or_else(|| (0..self.list.len()).find(fits))
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }
}

/// Клавиша, которая меняет уровень, пока зажата, и что она при этом включает.
fn holder(map: &mut Map, group: u32, wanted: &[u32], mut codes: impl Iterator<Item = u16>) -> Option<(u16, u32)> {
    map.scratch.update_mask(0, 0, 0, 0, 0, group);
    let code = codes.find(|c| wanted.contains(&read(&map.scratch, *c).0))?;
    let mut state = xkb::State::new(&map.keymap);
    state.update_mask(0, 0, 0, 0, 0, group);
    state.update_key(key(code), xkb::KeyDirection::Down);
    let mask = state.serialize_mods(xkb::STATE_MODS_DEPRESSED);
    (mask != 0).then_some((code, mask))
}

fn read(state: &xkb::State, code: u16) -> (u32, Option<char>) {
    let ch = char::from_u32(state.key_get_utf32(key(code))).filter(|c| *c != '\0');
    (state.key_get_one_sym(key(code)).raw(), ch)
}

fn mask_of(keymap: &xkb::Keymap, modifier: &str) -> u32 {
    1u32.checked_shl(keymap.mod_get_index(modifier)).unwrap_or(0)
}

/// Включает раскладку, если включена другая. Клавиши, которые переключают на следующую,
/// отсчитывают от неё.
fn select(state: &mut xkb::State, group: u32) {
    if state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE) != group {
        let part = |which| state.serialize_mods(which);
        let (held, latched, locked) =
            (part(xkb::STATE_MODS_DEPRESSED), part(xkb::STATE_MODS_LATCHED), part(xkb::STATE_MODS_LOCKED));
        state.update_mask(held, latched, locked, 0, 0, group);
    }
}

/// Меняет только включённые «навсегда» клавиши: Caps Lock и подобные.
fn lock(state: &mut xkb::State, mask: u32, value: u32) {
    let part = |which| state.serialize_mods(which);
    let (held, latched, locked) =
        (part(xkb::STATE_MODS_DEPRESSED), part(xkb::STATE_MODS_LATCHED), part(xkb::STATE_MODS_LOCKED));
    let layout = |which| state.serialize_layout(which);
    let groups = (
        layout(xkb::STATE_LAYOUT_DEPRESSED),
        layout(xkb::STATE_LAYOUT_LATCHED),
        layout(xkb::STATE_LAYOUT_LOCKED),
    );
    state.update_mask(held, latched, locked & !mask | value & mask, groups.0, groups.1, groups.2);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(layout: &str, variant: &str, options: &str) -> String {
        let names = Names {
            model: "pc105".into(),
            layout: layout.into(),
            variant: variant.into(),
            options: options.into(),
        };
        names.keymap().unwrap_or_default()
    }

    fn layouts(layout: &str, variant: &str, options: &str) -> Layouts {
        Layouts::new(&[keymap(layout, variant, options)], 0, [].into_iter())
    }

    fn plain(code: u16) -> Stroke {
        Stroke { code, shift: None, level3: None }
    }

    #[test]
    fn languages_are_told_by_letters() {
        let l = layouts("us,ru,de,ua", ",,,", "");
        assert_eq!(l.len(), 4);
        assert_eq!((l.find(Lang::En), l.find(Lang::Ru)), (Some(0), Some(1)));
        // В украинской раскладке нет «ы»: русский текст ею не набрать.
        assert_eq!(layouts("ua", "", "").find(Lang::Ru), None);
        assert_eq!(layouts("ru", "phonetic", "").find(Lang::Ru), Some(0));
    }

    #[test]
    fn key_gives_a_letter_of_the_current_layout() {
        let mut l = layouts("us,ru", ",", "");
        assert_eq!(l.look(34).1, Some('g'));
        l.set_current(1);
        assert_eq!(l.look(34).1, Some('п'));
        l.follow(42, true);
        assert_eq!(l.look(34).1, Some('П'));
        assert!(l.mods().shift && !l.mods().ctrl);
        l.follow(42, false);
        l.follow(29, true);
        assert!(l.mods().ctrl);
    }

    #[test]
    fn text_is_turned_into_keys() {
        let mut l = layouts("us,ru", ",", "");
        let shift = Some(42);
        assert_eq!(l.strokes_for(1, "п ё"), Some(vec![plain(34), plain(57), plain(41)]));
        assert_eq!(l.strokes_for(1, "П,"), Some(vec![Stroke { shift, ..plain(34) }, Stroke { shift, ..plain(53) }]));
        assert_eq!(l.strokes_for(0, "g,"), Some(vec![plain(34), plain(51)]));
        assert_eq!(l.strokes_for(0, "п"), None, "в английской раскладке русской буквы нет");
        // Тире и ёлочки есть, только если их добавили в настройках.
        assert_eq!(l.strokes_for(1, "«"), None);
        let mut l = layouts("us,ru", ",", "misc:typo,lv3:ralt_switch");
        assert!(l.strokes_for(1, "«").unwrap()[0].level3.is_some());
    }

    #[test]
    fn caps_lock_swaps_cases() {
        let mut l = layouts("us,ru", ",", "");
        l.follow(58, true);
        l.follow(58, false);
        assert_eq!(l.look(34).1, Some('G'));
        assert_eq!(l.strokes_for(1, "Пп"), Some(vec![plain(34), Stroke { shift: Some(42), ..plain(34) }]));
        l.follow_led(xkb::LED_NAME_CAPS, false);
        assert_eq!(l.look(34).1, Some('g'), "рабочий стол сообщил, что Caps Lock выключен");
        l.follow_led(xkb::LED_NAME_CAPS, true);
        assert_eq!(l.look(34).1, Some('G'));
    }

    #[test]
    fn a_lamp_that_shows_the_layout_is_not_caps_lock() {
        let mut l = layouts("us,ru", ",", "grp_led:caps");
        l.set_current(1);
        l.follow_led(xkb::LED_NAME_CAPS, true);
        assert_eq!(l.look(34).1, Some('п'));
    }

    #[test]
    fn a_shift_that_switches_layouts_is_not_used_for_capitals() {
        let mut l = layouts("us,ru", ",", "grp:lshift_toggle");
        assert_eq!(l.strokes_for(0, "G").unwrap()[0].shift, Some(54));
    }

    #[test]
    fn keys_themselves_may_switch_layouts() {
        let after = |option: &str, start: usize, keys: &[u16]| {
            let mut l = layouts("us,ru", ",", option);
            l.set_current(start);
            keys.iter().for_each(|c| l.follow(*c, true));
            keys.iter().for_each(|c| l.follow(*c, false));
            l.current()
        };
        for (option, keys) in [("grp:alt_shift_toggle", &[56, 42][..]), ("grp:caps_toggle", &[58])] {
            assert_eq!((after(option, 0, keys), after(option, 1, keys)), (1, 0), "{option}");
        }
        assert_eq!(after("", 0, &[56, 42]), 0, "без такой настройки Alt+Shift ничего не значит");
        let mut l = layouts("us,ru", ",", "grp:switch");
        l.follow(100, true);
        assert_eq!(l.look(34).1, Some('п'), "другая раскладка, пока держат правый Alt");
        l.follow(100, false);
        assert_eq!(l.look(34).1, Some('g'));
    }

    #[test]
    fn several_maps_are_numbered_through() {
        let both = [keymap("us", "", ""), keymap("нет такой", "", ""), keymap("ru", "", "")];
        let mut l = Layouts::new(&both, 2, [].into_iter());
        assert_eq!((l.len(), l.find(Lang::Ru), l.find(Lang::En)), (3, Some(2), Some(0)));
        assert_eq!(l.look(34).1, Some('п'));
        l.set_current(1);
        assert_eq!(l.look(34), (0, None));
    }

    #[test]
    fn last_used_layout_of_a_language_is_preferred() {
        let mut l = layouts("us,ru,us", ",,dvorak", "");
        assert_eq!(l.find(Lang::En), Some(0));
        l.set_current(2);
        l.set_current(1);
        assert_eq!(l.find(Lang::En), Some(2));
        assert_eq!(l.latin_key('p'), Some(19), "в Дворак «p» стоит на клавише «r»");
    }
}
