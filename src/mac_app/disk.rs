//! Работа с диском — в своём потоке: клавиатура не должна ждать, пока запишется файл.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, SystemTime};

use smart_keys::config::{read_config, save_config, AppConfig};
use smart_keys::system;

/// Как часто проверять, не поправили ли настройки руками.
pub const ROUND: Duration = Duration::from_secs(10);

pub enum Errand {
    Save(AppConfig),
    Autostart(bool),
    /// Узнать, игра ли это: номер программы и папка с ней.
    IsGame(i32, String),
    /// Ответить, когда всё, о чём просили раньше, сделано.
    Finish(Sender<()>),
}

pub enum News {
    /// Файл настроек поправили руками.
    Edited(AppConfig),
    /// Включён ли запуск вместе с macOS.
    Autostart(Option<bool>),
    AutostartFailed(String),
    Game(i32),
    /// Прошёл [`ROUND`].
    Round,
}

fn file_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn start(config: PathBuf, tell: impl Fn(News) + Send + 'static) -> Sender<Errand> {
    let (to_disk, errands) = channel();
    thread::spawn(move || {
        let mut known = file_time(&config);
        let mut autostart = None;
        loop {
            // Запись могли удалить и мимо нас, в настройках macOS.
            let now = system::autostart();
            if now != autostart {
                autostart = now;
                tell(News::Autostart(now));
            }
            match errands.recv_timeout(ROUND) {
                Ok(Errand::Save(settings)) => {
                    let _ = save_config(&settings, &config);
                    known = file_time(&config);
                }
                Ok(Errand::Autostart(on)) => {
                    if let Err(why) = system::set_autostart(on) {
                        tell(News::AutostartFailed(why.to_string()));
                    }
                }
                Ok(Errand::IsGame(pid, folder)) => {
                    if system::is_game(Path::new(&folder)) {
                        tell(News::Game(pid));
                    }
                }
                Ok(Errand::Finish(done)) => {
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    let time = file_time(&config);
                    if time.is_some() && time != known {
                        // Файл могли застать недописанным — тогда ждём следующей правки.
                        read_config(&config).into_iter().for_each(|settings| tell(News::Edited(settings)));
                        known = time;
                    }
                    tell(News::Round);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    to_disk
}
