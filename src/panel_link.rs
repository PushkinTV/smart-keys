//! Запускает окно настроек и обменивается с ним строками через его ввод и вывод.
//!
//! Оболочка живёт в том же потоке, что и перехват клавиатуры, и ждать ей нельзя: ни
//! запуска программы, ни места в трубе. Поэтому и запуск, и чтение, и запись — в своих
//! потоках, а оболочка только кладёт строку в очередь.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::thread;

/// Что пришло от окна.
#[derive(Debug, PartialEq)]
pub enum FromPanel {
    /// Окно запустилось; его номер процесса.
    Started(u32),
    Line(String),
    /// Окно закрыли. Внутри — почему не открылось, если не открылось.
    Closed(Option<String>),
}

pub struct PanelLink {
    to_panel: Sender<String>,
}

impl PanelLink {
    /// Открывает окно. `on_event` зовётся из другого потока.
    pub fn open(program: PathBuf, on_event: impl Fn(FromPanel) + Send + 'static) -> Self {
        let (to_panel, lines) = channel::<String>();
        thread::spawn(move || {
            let child = Command::new(&program)
                .arg("--panel")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let mut child = match child {
                Ok(child) => child,
                Err(why) => return on_event(FromPanel::Closed(Some(why.to_string()))),
            };
            on_event(FromPanel::Started(child.id()));
            let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                return on_event(FromPanel::Closed(None));
            };
            thread::spawn(move || {
                // Очередь закроется, когда `PanelLink` удалят, — вместе с ней и ввод окна,
                // а это для него знак закрыться самому.
                for line in lines {
                    if writeln!(input, "{line}").and_then(|()| input.flush()).is_err() {
                        break;
                    }
                }
            });
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    on_event(FromPanel::Line(line));
                }
            }
            let bad = child.wait().ok().filter(|s| !s.success()).map(|s| s.to_string());
            on_event(FromPanel::Closed(bad));
        });
        Self { to_panel }
    }

    /// Строка для окна. `false` — его уже нет.
    pub fn send(&self, line: String) -> bool {
        self.to_panel.send(line).is_ok()
    }
}

/// Где лежит программа с окном: рядом с нашей.
pub fn panel_program(own: &Path) -> PathBuf {
    own.with_file_name(format!("smart_keys_settings{}", std::env::consts::EXE_SUFFIX))
}
