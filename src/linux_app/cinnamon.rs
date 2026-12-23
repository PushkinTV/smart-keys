//! Cinnamon, рабочий стол Linux Mint, в сеансе Xorg. Начиная с версии 6.6 раскладку он держит
//! сам и чужое переключение тут же отменяет, поэтому просить надо его.

use std::sync::Arc;
use std::time::Duration;

use zbus::blocking::{connection, Connection, Proxy};

use super::desktop::Desktop;
use super::link::Wire;
use super::x11::{source_of, X11};

const PATIENCE: Duration = Duration::from_millis(200);

struct Cinnamon {
    server: Arc<X11>,
    bus: Connection,
}

/// Раскладка, как о ней рассказывает Cinnamon. Последнее — включена ли она сейчас.
type Source = (String, String, i32, String, String, String, String, String, String, String, i32, bool);

pub fn connect(keyboard: Wire) -> Result<Arc<dyn Desktop>, String> {
    let bus = connection::Builder::session().and_then(|bus| bus.method_timeout(PATIENCE).build());
    let bus = bus.map_err(|why| format!("нет связи с Cinnamon: {why}"))?;
    Ok(Arc::new(Cinnamon { server: X11::connect(keyboard)?, bus }))
}

impl Cinnamon {
    fn switch(&self, group: usize) -> zbus::Result<()> {
        let shell = Proxy::new(&self.bus, "org.Cinnamon", "/org/Cinnamon", "org.Cinnamon")?;
        let sources: Vec<Source> = shell.call("GetInputSources", &())?;
        let current = sources.iter().position(|source| source.11).unwrap_or(0);
        self.server.let_desktop_grab();
        shell.call_noreply("ActivateInputSourceIndex", &(source_of(group, current) as i32,))
    }
}

impl Desktop for Cinnamon {
    fn watch(&self, _changed: &dyn Fn()) {
        self.server.watch();
    }

    fn set_layout(&self, index: usize) {
        // В прежних версиях просить некого: раскладку там переключает X-сервер.
        if self.switch(index).is_err() {
            self.server.set_layout(index);
        }
    }

    fn welcome(&self) {
        self.server.welcome();
    }
}
