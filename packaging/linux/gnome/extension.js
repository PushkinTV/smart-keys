// Помощник SmartKeys в GNOME. В Wayland текущее окно и раскладку знает только сама оболочка,
// и рассказывает о них она только своим расширениям. Это передаёт их программе по D-Bus и
// переключает раскладку по её просьбе. Нажатий оно не видит.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {getInputSourceManager} from 'resource:///org/gnome/shell/ui/status/keyboard.js';

const KEYBOARD = 'SmartKeys virtual keyboard';
const PATH = '/io/github/PushkinTV/SmartKeys';
const INTERFACE = `
<node>
  <interface name="io.github.PushkinTV.SmartKeys">
    <method name="State"><arg type="s" direction="out"/></method>
    <method name="SetLayout"><arg type="u" direction="in"/></method>
    <method name="Windows"><arg type="s" direction="out"/></method>
    <signal name="Changed"><arg type="s"/></signal>
  </interface>
</node>`;

/** Столько ждём, пока новая раскладка дойдёт до клавиатуры, если об этом не скажут раньше. */
const APPLY_MS = 60;
/** Раскладки лежат по три в карте клавиш: карта сменилась, но ещё сменится и номер в ней. */
const GROUP_MS = 10;

/** Имена, под которыми окно знает рабочий стол. */
function namesOf(win) {
    const names = [win.get_wm_class(), win.get_wm_class_instance(), win.get_gtk_application_id(), win.get_sandboxed_app_id()];
    return names.filter(Boolean);
}

export default class SmartKeys extends Extension {
    enable() {
        const changed = () => this._changed();
        this._seat = (global.stage.context?.get_backend() ?? Clutter.get_default_backend()).get_default_seat();
        this._manager = getInputSourceManager();
        this._inputs = new Gio.Settings({schema_id: 'org.gnome.desktop.input-sources'});
        this._repeat = new Gio.Settings({schema_id: 'org.gnome.desktop.peripherals.keyboard'});

        this._seat.connectObject('device-added', changed, 'device-removed', changed, this);
        this._manager.connectObject('sources-changed', changed, 'current-source-changed', () => this._applying(), this);
        this._inputs.connectObject('changed', changed, this);
        this._repeat.connectObject('changed', changed, this);
        global.backend.connectObject(
            'keymap-layout-group-changed', () => this._timer && this._applied(),
            'keymap-changed', () => this._timer && this._wait(GROUP_MS), this);
        global.display.connectObject('notify::focus-window', () => this._look(), this);
        global.stage.connectObject('notify::key-focus', changed, this);
        // Когда курсор входит в поле, отдельного сигнала нет, но место курсора при этом меняется.
        Main.inputMethod.connectObject('notify::content-purpose', changed, 'cursor-location-changed', changed, this);

        this._bus = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._bus.export(Gio.DBus.session, PATH);
        this._look();
    }

    /** Экран заблокировали или расширение выключили: набирают уже не туда, куда мы знаем. */
    disable() {
        const last = JSON.stringify({...this._state(), private: true, off: true});
        for (const source of [this._seat, this._manager, this._inputs, this._repeat, global.backend, global.display,
            global.stage, Main.inputMethod, this._window])
            source?.disconnectObject(this);
        if (this._timer)
            GLib.source_remove(this._timer);
        this._bus.emit_signal('Changed', new GLib.Variant('(s)', [last]));
        this._bus.flush();
        this._bus.unexport();
        this._bus = this._seat = this._manager = this._inputs = this._repeat = this._window = null;
        this._timer = this._told = null;
    }

    // ── То, что зовёт программа ────────────────────────────────────

    State() {
        return JSON.stringify(this._state());
    }

    SetLayout(index) {
        this._manager.inputSources[index]?.activate(true);
    }

    Windows() {
        return JSON.stringify(global.get_window_actors().map(actor => namesOf(actor.meta_window)));
    }

    // ── Новости ────────────────────────────────────────────────────

    /** Начиная с GNOME 49 раскладка в меню уже новая, а клавиатура ещё печатает старой. */
    _applying() {
        if (global.backend.set_keymap_async)
            this._wait(APPLY_MS);
        else
            this._changed();
    }

    _wait(ms) {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = GLib.timeout_add(GLib.PRIORITY_HIGH, ms, () => {
            this._timer = null;
            this._changed();
            return GLib.SOURCE_REMOVE;
        });
    }

    _applied() {
        GLib.source_remove(this._timer);
        this._timer = null;
        this._changed();
    }

    _look() {
        this._window?.disconnectObject(this);
        this._window = global.display.focus_window;
        const changed = () => this._changed();
        this._window?.connectObject(
            'notify::wm-class', changed, 'notify::gtk-application-id', changed, 'notify::fullscreen', changed, this);
        this._changed();
    }

    /** Одна перемена приходит несколькими сигналами: рассказываем, когда закончились все. */
    _changed() {
        if (this._timer || this._queued)
            return;
        this._queued = true;
        Promise.resolve().then(() => {
            this._queued = false;
            const state = this._bus && this.State();
            if (!state || this._timer || state === this._told)
                return;
            this._told = state;
            this._bus.emit_signal('Changed', new GLib.Variant('(s)', [state]));
        });
    }

    _state() {
        const {inputSources, currentSource} = this._manager;
        const win = global.display.focus_window;
        const settings = this._inputs;
        return {
            // Сложный ввод (китайский, японский) печатает не то, что на клавишах.
            layouts: Object.values(inputSources).map(source => source.type === 'xkb' ? source.id : ''),
            current: currentSource?.index ?? 0,
            model: settings.settings_schema.has_key('xkb-model') ? settings.get_string('xkb-model') : '',
            options: settings.get_strv('xkb-options'),
            delay: this._repeat.get_boolean('repeat') ? this._repeat.get_uint('delay') : null,
            window: win?.get_id() ?? 0,
            names: win ? namesOf(win) : [],
            fullscreen: win?.is_fullscreen() ?? false,
            private: this._isPrivate(),
            keyboard: this._seat.list_devices().some(device => device.get_device_name() === KEYBOARD),
        };
    }

    /** Набирают пароль или что-то в самой оболочке: в поиске, в меню, в её вопросах. */
    _isPrivate() {
        const focus = global.stage.get_key_focus();
        const {currentFocus, content_purpose: purpose} = Main.inputMethod;
        const {PASSWORD, PIN} = Clutter.InputContentPurpose;
        return Main.modalCount > 0 ||
            (focus !== null && focus !== global.stage) ||
            (currentFocus !== null && [PASSWORD, PIN].includes(purpose)) ||
            this._manager.currentSource?.type === 'ibus';
    }
}
