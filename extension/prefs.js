// Quiet Clock — Settings window (Phase 6, ISC-25).
//
// The core is the single source of truth: this window reads the durations with
// `GetConfig`, writes them with `SetConfig` and resets the timer with `Reset`.
// There is no GSettings schema and no second copy of the values. The only
// settings are the two durations — the ISA forbids others — and they last for
// the daemon's session only. The Timer daemon group adds lifecycle buttons
// (start/stop/restart the systemd user service); they change no setting and only
// run `systemctl --user`.
//
// The window is built in code with Adwaita rows instead of a Gtk.Builder .ui
// file: for a handful of rows it keeps the whole settings surface in one
// readable file and needs no resource bundle or path lookup at install time.

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences, gettext as _} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

const LOG_PREFIX = '[quiet-clock]';
const DBUS_NAME = 'org.quietclock.Core';
const DBUS_PATH = '/org/quietclock/Core';
const DBUS_IFACE = 'org.quietclock.Core';
const DAEMON_SERVICE = 'quiet-clock.service';

const DEFAULT_FOCUS_MINUTES = 30;
const DEFAULT_BREAK_MINUTES = 5;
const MAX_MINUTES = 999;

export default class QuietClockPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        this._window = window;
        this._saved = null;
        this._loading = true;
        this._daemonButtons = [];
        // Async systemctl callbacks may outlive the window; drop the widget
        // references so they cannot touch destroyed rows or buttons.
        window.connect('close-request', () => {
            this._window = null;
            this._daemonStatusRow = null;
            this._daemonButtons = [];
        });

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

        const daemon = new Adw.PreferencesGroup({
            title: _('Timer daemon'),
            description: _('The timer daemon runs as the systemd user service ' +
                           'quiet-clock.service. Stopping or restarting it starts ' +
                           'again in Idle with the default durations.'),
        });
        page.add(daemon);

        this._daemonStatusRow = new Adw.ActionRow({
            title: _('Status'),
            subtitle: _('Checking…'),
        });
        daemon.add(this._daemonStatusRow);

        daemon.add(this._daemonRow(
            _('Start the timer daemon'),
            _('Launch quiet-clock.service if it is not running.'),
            _('Start'),
            () => this._daemonAction(
                'start',
                _('Timer daemon started.'),
                _('Could not start the timer daemon.'))));
        daemon.add(this._daemonRow(
            _('Stop the timer daemon'),
            _('Stop quiet-clock.service; stopping discards the current phase and durations.'),
            _('Stop'),
            () => this._daemonAction(
                'stop',
                _('Timer daemon stopped.'),
                _('Could not stop the timer daemon.'))));
        daemon.add(this._daemonRow(
            _('Restart the timer daemon'),
            _('Stop and start quiet-clock.service; it begins Idle with the default durations.'),
            _('Restart'),
            () => this._daemonAction(
                'restart',
                _('Timer daemon restarted.'),
                _('Could not restart the timer daemon.'))));

        this._refreshDaemonStatus();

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
            // the next change retries. The value was not applied.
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

    // --- Timer daemon -------------------------------------------------------

    _daemonRow(title, subtitle, label, onActivate) {
        const row = new Adw.ActionRow({title, subtitle});
        const button = new Gtk.Button({
            label,
            valign: Gtk.Align.CENTER,
        });
        button.connect('clicked', onActivate);
        row.add_suffix(button);
        row.activatable_widget = button;
        this._daemonButtons.push(button);
        return row;
    }

    /**
     * Run `systemctl --user <action> quiet-clock.service` without blocking the
     * preferences window, then refresh the status row.
     */
    _daemonAction(action, successMessage, failureMessage) {
        const systemctl = GLib.find_program_in_path('systemctl');
        if (!systemctl) {
            this._toast(_('Could not find systemctl on this system.'));
            return;
        }

        let proc;
        try {
            proc = Gio.Subprocess.new(
                [systemctl, '--user', action, DAEMON_SERVICE],
                Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE);
        } catch (err) {
            console.warn(`${LOG_PREFIX} cannot run systemctl --user ${action}: ${err.message}`);
            this._toast(failureMessage);
            return;
        }

        this._setDaemonBusy(true);
        proc.wait_check_async(null, (finished, result) => {
            let success = false;
            try {
                success = finished.wait_check_finish(result);
            } catch (err) {
                console.warn(`${LOG_PREFIX} systemctl --user ${action} failed: ${err.message}`);
            }
            this._setDaemonBusy(false);
            this._toast(success ? successMessage : failureMessage);
            this._refreshDaemonStatus();
        });
    }

    _setDaemonBusy(busy) {
        for (const button of this._daemonButtons)
            button.sensitive = !busy;
    }

    _refreshDaemonStatus() {
        if (!this._daemonStatusRow)
            return;

        const systemctl = GLib.find_program_in_path('systemctl');
        if (!systemctl) {
            this._daemonStatusRow.subtitle = _('Unknown');
            return;
        }

        let proc;
        try {
            proc = Gio.Subprocess.new(
                [systemctl, '--user', 'is-active', DAEMON_SERVICE],
                Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE);
        } catch (err) {
            console.warn(`${LOG_PREFIX} cannot query the timer daemon: ${err.message}`);
            this._daemonStatusRow.subtitle = _('Unknown');
            return;
        }

        proc.communicate_utf8_async(null, null, (finished, result) => {
            let output = '';
            try {
                const [, stdout] = finished.communicate_utf8_finish(result);
                output = (stdout ?? '').trim();
            } catch (err) {
                console.warn(`${LOG_PREFIX} cannot read the timer daemon status: ${err.message}`);
            }
            if (this._daemonStatusRow)
                this._daemonStatusRow.subtitle = this._daemonStatusText(output);
        });
    }

    _daemonStatusText(output) {
        switch (output) {
        case 'active':
            return _('Running');
        case 'activating':
            return _('Starting…');
        case 'deactivating':
            return _('Stopping…');
        case 'reloading':
            return _('Reloading…');
        case 'failed':
            return _('Failed');
        default:
            return _('Stopped');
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
