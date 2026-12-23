//! Клавиши и раскладки: какой символ даёт нажатие, как напечатать свой текст и как
//! переключить язык. Раскладки macOS разрешает спрашивать только из главного потока.

use std::cell::RefCell;
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use smart_keys::keyboard_geo::{set_apple_russian, Lang};

use super::ffi::*;

pub const KEY_C: u16 = 8;
pub const KEY_S: u16 = 1;
pub const RETURN: u16 = 36;
pub const TAB: u16 = 48;
pub const SPACE: u16 = 49;
pub const BACKSPACE: u16 = 51;
pub const KEYPAD_ENTER: u16 = 76;
pub const FORWARD_DELETE: u16 = 117;

/// Больше символов в одно событие macOS не берёт.
pub const MAX_UNITS: usize = 20;

/// Событие, которым владеем мы.
pub struct Key(Event);

impl Key {
    pub fn raw(&self) -> Event {
        self.0
    }

    /// Помечает событие, чтобы узнать его, когда оно пройдёт через перехватчик.
    pub fn mark(&self, mark: i64) {
        unsafe { CGEventSetIntegerValueField(self.0, USER_DATA, mark) };
    }

    /// Копия чужого события: само оно живёт только до выхода из перехватчика.
    pub fn copy_of(event: Event) -> Self {
        Key(unsafe { CGEventCreateCopy(event) })
    }

    fn new(source: *mut c_void, key: u16, down: bool) -> Self {
        let event = unsafe { CGEventCreateKeyboardEvent(source, key, down) };
        // Иначе зажатый Shift или Option превратил бы стирание буквы в стирание слова.
        unsafe { CGEventSetFlags(event, 0) };
        Key(event)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

/// Печатает от имени программы.
pub struct Printer(*mut c_void);

impl Printer {
    pub fn new() -> Self {
        let source = unsafe { CGEventSourceCreate(PRIVATE_SOURCE) };
        // Обычно после чужого нажатия macOS на четверть секунды глохнет к клавиатуре.
        unsafe { CGEventSourceSetLocalEventsSuppressionInterval(source, 0.0) };
        Self(source)
    }

    pub fn press(&self, key: u16, times: usize) -> Vec<Key> {
        (0..times).flat_map(|_| [Key::new(self.0, key, true), Key::new(self.0, key, false)]).collect()
    }

    /// Такое же нажатие, но новое. Копия годится не всегда: если событие уже помечено, на копии
    /// macOS оставит прежнюю метку, какую ей ни ставь.
    pub fn again(&self, event: Event, ch: char) -> Key {
        let key = Key::new(self.0, unsafe { CGEventGetIntegerValueField(event, KEYCODE) as u16 }, true);
        unsafe { CGEventSetFlags(key.raw(), CGEventGetFlags(event)) };
        // Раскладка к этому времени может быть уже другой.
        if !ch.is_control() {
            set_text(key.raw(), ch);
        }
        key
    }

    /// Текст печатается символами, а не клавишами: раскладка ему не важна. `units` — сколько
    /// символов класть в одно нажатие, не больше.
    pub fn text(&self, text: &str, units: usize) -> Vec<Key> {
        let mut out = Vec::new();
        for part in chunks(text, units) {
            let keys = self.press(0, 1);
            keys.iter().for_each(|key| set_units(key.raw(), &part));
            out.extend(keys);
        }
        out
    }
}

fn set_units(event: Event, text: &[u16]) {
    unsafe { CGEventKeyboardSetUnicodeString(event, text.len() as _, text.as_ptr()) };
}

/// Велит программе ввести этот символ, какая бы раскладка в ней ни стояла.
pub fn set_text(event: Event, ch: char) {
    set_units(event, ch.encode_utf16(&mut [0; 2]));
}

/// Сочетание клавиш: символа оно не вводит.
pub fn is_shortcut(flags: u64) -> bool {
    flags & (COMMAND | CONTROL | FN) != 0
}

/// Сочетания, после которых текст и курсор точно на месте: ⌘C, ⌘S и смена раскладки. А
/// клавиша «удалить вперёд» меняет только то, что справа от курсора.
pub fn is_harmless(key: u16, flags: u64) -> bool {
    match flags & (COMMAND | CONTROL | OPTION | SHIFT) {
        COMMAND => matches!(key, KEY_C | KEY_S),
        held => (key == SPACE && matches!(held & !OPTION, CONTROL)) || (key == FORWARD_DELETE && held == 0),
    }
}

/// Режет текст на куски для событий, не разрывая символы из двух половин.
fn chunks(text: &str, most: usize) -> Vec<Vec<u16>> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    for ch in text.chars() {
        let mut units = [0u16; 2];
        let units = ch.encode_utf16(&mut units);
        match out.last_mut() {
            Some(part) if part.len() + units.len() <= most => part.extend_from_slice(units),
            _ => out.push(units.to_vec()),
        }
    }
    out
}

thread_local! {
    /// Русская и английская раскладки, с которыми человек печатал последними. На один язык
    /// их бывает включено несколько, и возвращать надо ту, к которой он привык.
    static USED: RefCell<[Option<String>; 2]> = const { RefCell::new([None, None]) };
}

struct Source(InputSource);

impl Drop for Source {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

impl Source {
    fn current() -> Option<Self> {
        let source = unsafe { TISCopyCurrentKeyboardInputSource() };
        (!source.is_null()).then(|| Source(source))
    }

    fn property<T>(&self, key: &NSString) -> Option<&T> {
        unsafe { (TISGetInputSourceProperty(self.0, key) as *const T).as_ref() }
    }

    fn id(&self) -> Option<String> {
        self.property::<NSString>(unsafe { kTISPropertyInputSourceID }).map(|id| id.to_string())
    }

    /// Обычная раскладка, а не иероглифы и не другой способ ввода, где нажатие — ещё не
    /// символ на экране.
    fn is_layout(&self) -> bool {
        self.property::<NSString>(unsafe { kTISPropertyInputSourceType })
            .is_some_and(|kind| kind == unsafe { kTISTypeKeyboardLayout })
    }

    fn is_for(&self, lang: Lang) -> bool {
        let code = match lang {
            Lang::Ru => "ru",
            Lang::En => "en",
        };
        let languages = self.property::<NSArray<NSString>>(unsafe { kTISPropertyInputSourceLanguages });
        languages.and_then(|all| all.firstObject()).is_some_and(|first| first.to_string() == code)
    }
}

/// Что ввело нажатие.
#[derive(Debug, PartialEq)]
pub enum Typed {
    Char(char),
    /// Надстрочный знак: ждёт свою букву и сам на экране ещё не стоит.
    Accent,
    /// Стрелки, F-клавиши и всё, чего мы не понимаем: текст слева мог стать другим.
    Unknown,
}

/// Символ нажатия в текущей раскладке. `accent` — надстрочный знак, который ждёт буквы.
pub fn typed(event: Event, accent: &mut u32) -> Typed {
    let (key, flags) = unsafe { (CGEventGetIntegerValueField(event, KEYCODE) as u16, CGEventGetFlags(event)) };
    match key {
        RETURN | KEYPAD_ENTER => return Typed::Char('\n'),
        TAB => return Typed::Char('\t'),
        SPACE if flags & OPTION == 0 && *accent == 0 => return Typed::Char(' '),
        _ => {}
    }
    let Some(source) = Source::current().filter(Source::is_layout) else { return Typed::Unknown };
    let Some(layout) = source.property::<NSData>(unsafe { kTISPropertyUnicodeKeyLayoutData }) else {
        return Typed::Unknown;
    };
    // В том же порядке, что и биты состояния клавиш в `UCKeyTranslate`.
    let held = [(SHIFT, 2), (CAPS, 4), (OPTION, 8)];
    let modifiers = held.iter().filter(|(flag, _)| flags & flag != 0).map(|(_, bit)| bit).sum();
    let mut out = [0u16; 8];
    let mut length = 0;
    let failed = unsafe {
        UCKeyTranslate(
            layout.as_bytes_unchecked().as_ptr().cast(),
            key,
            0,
            modifiers,
            CGEventGetIntegerValueField(event, KEYBOARD_TYPE) as u32,
            0,
            accent,
            out.len() as _,
            &mut length,
            out.as_mut_ptr(),
        )
    } != 0;
    if failed {
        return Typed::Unknown;
    }
    let mut chars = char::decode_utf16(out[..length as usize].iter().copied());
    match (chars.next(), chars.next()) {
        (None, _) if *accent != 0 => Typed::Accent,
        // На клавиатурах без клавиши у левого Shift «Русская – ПК» вместо большой «Ё»
        // вводит похожую латинскую букву.
        (Some(Ok('Ë')), None) => Typed::Char('Ё'),
        (Some(Ok(ch)), None) if !ch.is_control() => Typed::Char(ch),
        _ => Typed::Unknown,
    }
}

/// Раскладка этого языка из тех, что включены в настройках macOS.
fn enabled(lang: Lang) -> Option<Source> {
    let filter: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
        &[unsafe { kTISPropertyInputSourceType }],
        &[unsafe { kTISTypeKeyboardLayout }],
    );
    let list = unsafe { TISCreateInputSourceList(filter.cast_unchecked::<AnyObject, AnyObject>(), 0) };
    let list = unsafe { Retained::from_raw(list) }?;
    let all = list.iter().map(|source| Source(Retained::into_raw(source).cast()));
    let mut all: Vec<Source> = all.filter(|source| source.is_for(lang)).collect();
    let used = USED.with_borrow(|used| used[lang as usize].clone());
    let at = all.iter().position(|source| source.id() == used).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

/// Переключает раскладку на нужный язык, если она включена в настройках macOS.
pub fn select(lang: Lang) -> bool {
    enabled(lang).is_some_and(|source| unsafe { TISSelectInputSource(source.0) } == 0)
}

/// Раскладку переключили или поменяли их список в настройках macOS. Запоминает, какой
/// пользуется человек, и сообщает движку, какая из русских это: «Русская» или «Русская – ПК».
pub fn notice_layouts() {
    if let Some(now) = Source::current().filter(Source::is_layout) {
        for lang in [Lang::Ru, Lang::En].into_iter().filter(|lang| now.is_for(*lang)) {
            USED.with_borrow_mut(|used| used[lang as usize] = now.id());
        }
    }
    let russian = enabled(Lang::Ru).and_then(|source| source.id());
    set_apple_russian(russian.as_deref() == Some("com.apple.keylayout.Russian"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_between_characters() {
        let text = "очень длинное предложение 😀😀 до конца";
        let parts = chunks(text, MAX_UNITS);
        assert!(parts.iter().all(|p| p.len() <= MAX_UNITS));
        assert_eq!(parts.iter().map(|p| String::from_utf16(p).expect("символ разрезан")).collect::<String>(), text);
        // Половинки смайлика не должны разойтись по разным событиям.
        assert_eq!(chunks(&format!("{}😀", "я".repeat(19)), MAX_UNITS)[0].len(), 19);
        assert_eq!(chunks("я😀", 1).iter().map(Vec::len).collect::<Vec<_>>(), [1, 2]);
        assert!(chunks("", 1).is_empty());
    }
}
