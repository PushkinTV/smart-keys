// Рассказывает SmartKeys, какое окно впереди. Выполняет это KWin; в Plasma 5 и 6 одно и то
// же называется по-разному. Начало сценария — в `kwin.rs`.
const NEWS = ["fullScreenChanged", "desktopFileNameChanged", "windowClassChanged"];
let current = null;

// Закрытое окно может не ответить ни на один вопрос, а сценарий должен жить дальше.
function attempt(act) {
    try {
        return act();
    } catch (error) {
        return null;
    }
}

function report() {
    tell(attempt(() => ({ id: String(current.internalId), names: names(current), fullscreen: current.fullScreen })));
}

function look(window) {
    NEWS.forEach((news) => attempt(() => current[news].disconnect(report)));
    current = window;
    NEWS.forEach((news) => attempt(() => current[news].connect(report)));
    report();
    // Программы может уже не быть, как бы она ни закончилась: тогда сценарий убирает себя сам.
    callDBus("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "NameHasOwner", ME, (alive) => {
        if (!alive) {
            callDBus("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", "smart-keys");
        }
    });
}

(workspace.windowActivated || workspace.clientActivated).connect(look);
look(workspace.activeWindow || workspace.activeClient);
