// Quiet Clock — Settings window (Phase 6, ISC-25).
//
// The core is the single source of truth: this window reads the durations with
// `GetConfig`, writes them with `SetConfig` and resets the timer with `Reset`.
// There is no GSettings schema and no second copy of the values. Only the two
// durations and the reset action live here — the ISA forbids other settings.
//
// The window is built in code with Adwaita rows instead of a Gtk.Builder .ui
// file: for three rows it keeps the whole settings surface in one readable
// file and needs no resource bundle or path lookup at install time.

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences, gettext as _} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

const LOG_PREFIX = '[quiet-clock]';
const DBUS_NAME = 'org.quietclock.Core';
const DBUS_PATH = '/org/quietclock/Core';
const DBUS_IFACE = 'org.quietclock.Core';

const DEFAULT_FOCUS_MINUTES = 25;
const DEFAULT_BREAK_MINUTES = 5;
const MAX_MINUTES = 999;

export default class QuietClockPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        this._window = window;
        this._saved = null;
        this._loading = true;

        const page = new Adw.PreferencesPage({
            title: _('Quiet Clock'),
            icon_name: 'preferences-system-time-symbolic',
        });
        window.add(page);

        const [focus, breakMinutes] = this._readConfig();

        const durations = new Adw.PreferencesGroup({
            title: _('Durations'),
            description: _('Whole minutes, at least 1. ' +
                           'A change applies from the next phase.'),
        });
        page.add(durations);

        this._focusRow = this._durationRow(_('Focus duration'), focus);
        this._breakRow = this._durationRow(_('Break duration'), breakMinutes);
        durations.add(this._focusRow);
        durations.add(this._breakRow);

        const timer = new Adw.PreferencesGroup({
            title: _('Timer'),
            description: _('Stop whatever the timer is doing and go back to idle. ' +
                           'The durations above are kept.'),
        });
        page.add(timer);

        const resetRow = new Adw.ActionRow({
            title: _('Reset timer'),
            subtitle: _('Discards the current phase and stops the overtime blink.'),
        });
        const resetButton = new Gtk.Button({
            label: _('Reset'),
            valign: Gtk.Align.CENTER,
        });
        resetButton.connect('clicked', () => this._resetTimer());
        resetRow.add_suffix(resetButton);
        resetRow.activatable_widget = resetButton;
        timer.add(resetRow);

        this._saved = [focus, breakMinutes];
        this._loading = false;
    }

    // --- Adwaita rows -------------------------------------------------------

    _durationRow(title, minutes) {
        const row = new Adw.SpinRow({
            title,
            subtitle: _('Minutes'),
            adjustment: new Gtk.Adjustment({
                lower: 1,
                upper: MAX_MINUTES,
                step_increment: 1,
                page_increment: 5,
                value: minutes,
            }),
            digits: 0,
        });
        row.connect('notify::value', () => this._onDurationsChanged());
        return row;
    }

    _onDurationsChanged() {
        if (this._loading || !this._focusRow || !this._breakRow)
            return;

        const focus = Math.round(this._focusRow.value);
        const breakMinutes = Math.round(this._breakRow.value);
        if (this._saved && focus === this._saved[0] && breakMinutes === this._saved[1])
            return;

        try {
            this._call('SetConfig', new GLib.Variant('(uu)', [focus, breakMinutes]));
            this._saved = [focus, breakMinutes];
        } catch (err) {
            // Keep the rows as the user left them: the daemon may come back and
            // the next change retries. Nothing was persisted.
            console.warn(`${LOG_PREFIX} SetConfig failed: ${err.message}`);
            this._toast(_('Could not save the durations. Is the timer daemon running?'));
        }
    }

    _resetTimer() {
        try {
            this._call('Reset');
            this._toast(_('Timer reset to idle.'));
        } catch (err) {
            console.warn(`${LOG_PREFIX} Reset failed: ${err.message}`);
            this._toast(_('Could not reset the timer. Is the timer daemon running?'));
        }
    }

    // --- D-Bus --------------------------------------------------------------

    _readConfig() {
        try {
            const [focus, breakMinutes] = this._call('GetConfig').deepUnpack();
            return [focus, breakMinutes];
        } catch (err) {
            console.warn(`${LOG_PREFIX} GetConfig failed, showing defaults: ${err.message}`);
            return [DEFAULT_FOCUS_MINUTES, DEFAULT_BREAK_MINUTES];
        }
    }

    /** One synchronous call, never auto-starting a service that is not there. */
    _call(method, params = null) {
        return Gio.DBus.session.call_sync(
            DBUS_NAME,
            DBUS_PATH,
            DBUS_IFACE,
            method,
            params,
            null,
            Gio.DBusCallFlags.NO_AUTO_START,
            -1,
            null);
    }

    _toast(message) {
        this._window?.add_toast(new Adw.Toast({title: message}));
    }
}
