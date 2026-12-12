// Quiet Clock — GNOME Shell extension (Phase 6).
//
// A thin GJS client for the Rust core: it renders the latest display string,
// forwards clicks and menus, blinks the overtime background and shows the one
// notification per break. It owns no timekeeping and no state of its own.
//
// D-Bus contract: dbus/README.md. Core: `org.quietclock.Core` on the session
// bus. UUID: quiet-clock@quietclock.org

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {Extension, gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {blinkIntervalMs, primaryClickCommand, showEndBreak, showsBreakStyle, showsFocusStyle}
    from './logic.js';

const LOG_PREFIX = '[quiet-clock]';
const DBUS_NAME = 'org.quietclock.Core';
const DBUS_PATH = '/org/quietclock/Core';
const DBUS_IFACE = 'org.quietclock.Core';

const RETRY_MIN_MS = 1000;
const RETRY_MAX_MS = 30000;
const UNAVAILABLE_TEXT = '--:--';
const BREAK_STYLE = 'quiet-clock-break';
const FOCUS_STYLE = 'quiet-clock-focus';
const BLINK_OFF_STYLE = 'quiet-clock-blink-off';

export default class QuietClockExtension extends Extension {
    enable() {
        this._enabled = true;
        this._state = null;
        this._blinkHz = 0;
        this._blinkSource = 0;
        this._retrySource = 0;
        this._retryDelay = RETRY_MIN_MS;
        this._proxy = null;
        this._signalId = 0;
        this._ownerId = 0;
        this._lastBreakId = null;

        this._buildIndicator();
        Main.panel.addToStatusArea(this.uuid, this._indicator);
        this._connectCore();

        console.debug(`${LOG_PREFIX} enabled`);
    }

    disable() {
        this._enabled = false;

        this._cancelRetry();
        this._stopBlink();

        if (this._proxy) {
            if (this._signalId)
                this._proxy.disconnect(this._signalId);
            if (this._ownerId)
                this._proxy.disconnect(this._ownerId);
            this._proxy = null;
        }
        this._signalId = 0;
        this._ownerId = 0;

        if (this._indicator) {
            this._indicator.destroy();
            this._indicator = null;
        }

        this._label = null;
        this._settingsItem = null;
        this._endBreakItem = null;
        this._state = null;
        this._lastBreakId = null;

        console.debug(`${LOG_PREFIX} disabled`);
    }

    // --- UI -----------------------------------------------------------------

    _buildIndicator() {
        const indicator = new PanelMenu.Button(0.5, _('Quiet Clock'), false);
        this._label = new St.Label({
            text: UNAVAILABLE_TEXT,
            style_class: 'quiet-clock-label',
            y_align: Clutter.ActorAlign.CENTER,
        });
        indicator.add_child(this._label);

        // GNOME 51's PanelMenu.Button toggles its menu from a ClickGesture on
        // every press. Disable that gesture so a left click is a command (ISC-7)
        // rather than a menu, and handle both buttons ourselves below.
        indicator._clickGesture?.set_enabled(false);
        indicator.connect('button-press-event', this._onButtonPress.bind(this));

        this._settingsItem = new PopupMenu.PopupMenuItem(_('Settings'));
        this._settingsItem.connect('activate', () => {
            this._indicator?.menu.close();
            this.openPreferences();
        });
        indicator.menu.addMenuItem(this._settingsItem);

        // Only present while a break is counting down (ISC-9); toggled from
        // every rendered state so it appears and disappears with the state.
        this._endBreakItem = new PopupMenu.PopupMenuItem(_('End break'));
        this._endBreakItem.connect('activate', () => {
            this._indicator?.menu.close();
            this._call('EndBreak');
        });
        this._endBreakItem.visible = false;
        indicator.menu.addMenuItem(this._endBreakItem);

        this._indicator = indicator;
    }

    _onButtonPress(_actor, event) {
        const button = event.get_button();
        if (button === Clutter.BUTTON_PRIMARY) {
            this._indicator?.menu.close();
            this._onPrimaryClick();
        } else if (button === Clutter.BUTTON_SECONDARY) {
            this._indicator?.menu.toggle();
        }
        return Clutter.EVENT_STOP;
    }

    _onPrimaryClick() {
        const command = primaryClickCommand(this._state);
        if (command)
            this._call(command);
    }

    _syncMenu() {
        if (this._endBreakItem)
            this._endBreakItem.visible = showEndBreak(this._state);
    }

    // --- D-Bus client -------------------------------------------------------

    _connectCore() {
        if (!this._enabled)
            return;

        try {
            this._proxy = Gio.DBusProxy.new_sync(
                Gio.DBus.session,
                Gio.DBusProxyFlags.DO_NOT_LOAD_PROPERTIES,
                null,
                DBUS_NAME,
                DBUS_PATH,
                DBUS_IFACE,
                null);
        } catch (err) {
            this._proxy = null;
            console.warn(`${LOG_PREFIX} cannot create the D-Bus proxy: ${err.message}`);
            this._scheduleRetry();
            return;
        }

        this._signalId = this._proxy.connect('g-signal', this._onSignal.bind(this));
        this._ownerId = this._proxy.connect('notify::g-name-owner',
            this._onNameOwnerChanged.bind(this));
        this._syncState();
    }

    _onNameOwnerChanged() {
        if (!this._enabled || !this._proxy)
            return;

        if (this._proxy.g_name_owner === null) {
            // The core is down; stop pretending the frozen digits are real.
            this._showUnavailable();
            this._scheduleRetry();
        } else {
            this._retryDelay = RETRY_MIN_MS;
            this._syncState();
        }
    }

    _syncState() {
        if (!this._enabled || !this._proxy)
            return;

        this._proxy.call(
            'GetState',
            null,
            Gio.DBusCallFlags.NO_AUTO_START,
            -1,
            null,
            (proxy, result) => {
                if (!this._enabled || proxy !== this._proxy)
                    return;

                try {
                    const [state, display, blinkHz] = proxy.call_finish(result).deepUnpack();
                    this._applyState(state, display, blinkHz);
                    this._retryDelay = RETRY_MIN_MS;
                    this._cancelRetry();
                } catch (err) {
                    if (proxy.g_name_owner !== null)
                        console.warn(`${LOG_PREFIX} GetState failed: ${err.message}`);
                    this._showUnavailable();
                    this._scheduleRetry();
                }
            });
    }

    _call(method) {
        if (!this._proxy)
            return;

        this._proxy.call(
            method,
            null,
            Gio.DBusCallFlags.NO_AUTO_START,
            -1,
            null,
            (proxy, result) => {
                if (!this._enabled || proxy !== this._proxy)
                    return;

                try {
                    proxy.call_finish(result);
                } catch (err) {
                    if (proxy.g_name_owner !== null)
                        console.warn(`${LOG_PREFIX} ${method} failed: ${err.message}`);
                    this._scheduleRetry();
                }
            });
    }

    _onSignal(_proxy, _sender, signal, params) {
        if (!this._enabled)
            return;

        try {
            if (signal === 'StateChanged') {
                const [state, display, blinkHz] = params.deepUnpack();
                this._applyState(state, display, blinkHz);
            } else if (signal === 'BreakEnded') {
                const [breakId] = params.deepUnpack();
                if (breakId === this._lastBreakId)
                    return;
                this._lastBreakId = breakId;
                Main.notify(
                    _('Break over'),
                    _('Your break has ended. Return to work when you are ready.'));
            }
        } catch (err) {
            console.warn(`${LOG_PREFIX} bad ${signal} signal: ${err.message}`);
        }
    }

    _scheduleRetry() {
        if (!this._enabled || this._retrySource)
            return;

        const delay = this._retryDelay;
        this._retryDelay = Math.min(this._retryDelay * 2, RETRY_MAX_MS);
        this._retrySource = GLib.timeout_add(
            GLib.PRIORITY_DEFAULT,
            delay,
            () => {
                this._retrySource = 0;
                if (!this._proxy)
                    this._connectCore();
                else
                    this._syncState();
                return GLib.SOURCE_REMOVE;
            });
    }

    _cancelRetry() {
        if (this._retrySource) {
            GLib.source_remove(this._retrySource);
            this._retrySource = 0;
        }
        this._retryDelay = RETRY_MIN_MS;
    }

    // --- Rendering and blinking --------------------------------------------

    _applyState(state, display, blinkHz) {
        if (typeof state !== 'string' || typeof display !== 'string')
            return;

        const hz = typeof blinkHz === 'number' ? blinkHz : 0;

        this._state = state;

        // ISC-5, belt-and-braces: the core emits only on change, and we still
        // avoid touching the label when the text is identical.
        if (this._label.text !== display)
            this._label.text = display;

        // BreakRunning and Overtime are white on green; only overtime blinks,
        // and only its background. FocusRunning and FocusFinished are white on
        // red, always steady.
        if (showsBreakStyle(state)) {
            this._label.remove_style_class_name(FOCUS_STYLE);
            this._label.add_style_class_name(BREAK_STYLE);
            if (state === 'Overtime')
                this._startBlink(hz);
            else
                this._stopBlink();
        } else if (showsFocusStyle(state)) {
            this._stopBlink();
            this._label.remove_style_class_name(BREAK_STYLE);
            this._label.add_style_class_name(FOCUS_STYLE);
        } else {
            this._stopBlink();
            this._label.remove_style_class_name(BREAK_STYLE);
            this._label.remove_style_class_name(FOCUS_STYLE);
        }

        this._syncMenu();
    }

    _showUnavailable() {
        this._state = null;

        if (this._label.text !== UNAVAILABLE_TEXT)
            this._label.text = UNAVAILABLE_TEXT;

        this._stopBlink();
        this._label.remove_style_class_name(BREAK_STYLE);
        this._label.remove_style_class_name(FOCUS_STYLE);
        this._syncMenu();
    }

    _startBlink(hz) {
        if (!(hz > 0)) {
            this._stopBlink();
            return;
        }

        // A StateChanged arrives every second during overtime; re-arming on
        // each one would jitter the phase. Only a rate change restarts it.
        if (this._blinkSource && this._blinkHz === hz)
            return;

        this._stopBlink();
        this._blinkHz = hz;
        // Only the background blinks: the digits keep their white text and stay
        // fully readable throughout (ISC-18).
        this._label.remove_style_class_name(BLINK_OFF_STYLE);
        this._blinkSource = GLib.timeout_add(
            GLib.PRIORITY_DEFAULT,
            blinkIntervalMs(hz),
            () => {
                if (!this._enabled || !this._label)
                    return GLib.SOURCE_REMOVE;
                if (this._label.has_style_class_name(BLINK_OFF_STYLE))
                    this._label.remove_style_class_name(BLINK_OFF_STYLE);
                else
                    this._label.add_style_class_name(BLINK_OFF_STYLE);
                return GLib.SOURCE_CONTINUE;
            });
    }

    _stopBlink() {
        if (this._blinkSource) {
            GLib.source_remove(this._blinkSource);
            this._blinkSource = 0;
        }
        this._blinkHz = 0;
        if (this._label)
            this._label.remove_style_class_name(BLINK_OFF_STYLE);
    }
}
