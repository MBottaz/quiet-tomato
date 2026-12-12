// Quiet Clock — preferences placeholder (Phase 5).
//
// Phase 6 replaces this with the real Settings window: two spin rows bound
// to the core's `GetConfig`/`SetConfig` over D-Bus. The menu's Settings item
// must open *something* already, so this stub exists only to prove the path
// (Extension.openPreferences → this file) works.

import Adw from 'gi://Adw';

import {ExtensionPreferences, gettext as _} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

export default class QuietClockPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const page = new Adw.PreferencesPage({
            title: _('Quiet Clock'),
            icon_name: 'preferences-system-time-symbolic',
        });
        window.add(page);

        const group = new Adw.PreferencesGroup({title: _('Settings')});
        page.add(group);

        group.add(new Adw.ActionRow({
            title: _('Settings arrive in Phase 6'),
            subtitle: _('Focus and break durations are already stored by the core; ' +
                        'this window will edit them here.'),
        }));
    }
}
