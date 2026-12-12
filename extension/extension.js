// Quiet Clock — GNOME Shell extension skeleton (Phase 1).
//
// This file exists only to prove the extension loads, adds one panel item and
// removes it cleanly. There is no D-Bus, no timer and no click handling yet:
// those arrive in Phase 5, against the contract in dbus/README.md.
//
// UUID: quiet-clock@quietclock.org

import Clutter from 'gi://Clutter';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';

const LOG_PREFIX = '[quiet-clock]';

export default class QuietClockExtension extends Extension {
    enable() {
        // GNOME 51 requires a PanelMenu.Button for status-area entries, so the
        // digits live in a label child. A menu is attached in Phase 5.
        this._indicator = new PanelMenu.Button(0.0, this.metadata.name, true);
        this._indicator.add_child(
            new St.Label({
                text: '--:--',
                style_class: 'quiet-clock-label',
                y_align: Clutter.ActorAlign.CENTER,
            }),
        );

        Main.panel.addToStatusArea(this.uuid, this._indicator);

        console.log(`${LOG_PREFIX} skeleton enabled (${this.uuid})`);
    }

    disable() {
        this._indicator?.destroy();
        this._indicator = null;

        console.log(`${LOG_PREFIX} skeleton disabled (${this.uuid})`);
    }
}
