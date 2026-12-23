//! Кто сейчас за компьютером.
//!
//! Доступ к клавиатурам программе даёт её файл, а запустить его может любой пользователь
//! компьютера — и подделать может всё, что узнаёт второй процесс: шину, номер сеанса,
//! переменные. Поэтому клавиатурный процесс проверяет сам, и только по тому, что пишет
//! система.

use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::evdev::{Access, Watch};

/// Сюда logind и elogind записывают, чей сеанс сейчас на экране.
const SEATS: &str = "/run/systemd/seats";
/// Без них об этом говорит открытая консоль: её отдают тому, кто на ней вошёл.
const CONSOLE: &str = "/sys/class/tty/tty0/active";

pub struct Seat {
    pub name: String,
    user: u32,
    proof: Proof,
}

enum Proof {
    /// У человека и без программы есть доступ ко всем клавиатурам: проверять нечего.
    NotNeeded,
    Logind(PathBuf),
    Console(File),
    /// Узнать не у кого. Значит, нельзя.
    Missing,
}

impl Seat {
    pub fn new(access: &Access) -> Self {
        let name = seat_name(&std::env::var("XDG_SEAT").unwrap_or_default());
        let proof = if !access.is_only_ours() {
            Proof::NotNeeded
        } else if Path::new(SEATS).is_dir() {
            Proof::Logind(Path::new(SEATS).join(&name))
        } else {
            File::open(CONSOLE).map_or(Proof::Missing, Proof::Console)
        };
        Self { name, user: unsafe { libc::getuid() }, proof }
    }

    /// Просит сообщать о переменах вместе с новостями об устройствах.
    pub fn follow(&self, watch: &Watch) -> io::Result<()> {
        match self.proof {
            Proof::Logind(_) => watch.add(Path::new(SEATS), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_DELETE),
            _ => Ok(()),
        }
    }

    /// Консоль о переменах сообщает сама, через свой файл.
    pub fn console(&self) -> Option<RawFd> {
        if let Proof::Console(file) = &self.proof { Some(file.as_raw_fd()) } else { None }
    }

    /// За компьютером ли сейчас тот, кто нас запустил.
    pub fn is_ours(&mut self) -> bool {
        match &mut self.proof {
            Proof::NotNeeded => true,
            Proof::Logind(file) => fs::read_to_string(file).is_ok_and(|text| is_active(&text, self.user)),
            Proof::Console(file) => {
                let mut name = String::new();
                let read = file.rewind().and_then(|()| file.read_to_string(&mut name));
                read.is_ok() && fs::metadata(Path::new("/dev").join(name.trim())).is_ok_and(|tty| tty.uid() == self.user)
            }
            Proof::Missing => false,
        }
    }
}

fn is_active(seat: &str, user: u32) -> bool {
    seat.lines().filter_map(|line| line.strip_prefix("ACTIVE_UID=")).any(|uid| uid.trim().parse() == Ok(user))
}

/// Название места приходит от человека, а станет частью пути.
fn seat_name(asked: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let good = asked.starts_with("seat") && asked.len() < 64 && asked.chars().all(plain);
    if good { asked } else { "seat0" }.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_person_on_the_screen_is_active() {
        let seat = "# This is private data. Do not parse.\nIS_SEAT0=1\nACTIVE=2\nACTIVE_UID=1000\nSESSIONS=2 c1\nUIDS=1000 1001\n";
        assert!(is_active(seat, 1000));
        assert!(!is_active(seat, 1001), "вошёл, но на экране другой");
        assert!(!is_active(seat, 100));
        assert!(!is_active("IS_SEAT0=1\nUIDS=1000\n", 1000), "на экране никого");
        assert!(!is_active("", 0));
        assert!(!is_active("ACTIVE_UID=\nINACTIVE_UID=1000\n", 1000));
    }

    #[test]
    fn seat_name_cannot_lead_out_of_its_folder() {
        assert_eq!(seat_name("seat1"), "seat1");
        assert_eq!(seat_name("seat-usb_2"), "seat-usb_2");
        for bad in ["", "../../tmp/seat", "seat/../x", "seat0\n", "/etc/passwd", "seat ", "сиденье", &"seat".repeat(40)] {
            assert_eq!(seat_name(bad), "seat0", "{bad}");
        }
    }
}
