//! What changing a row of the Settings screen does.

use chorus_client_core::account_settings::{self, Net};
use chorus_client_core::sound_choice::SoundMenu;
use chorus_domain::quality::StreamQuality;
use chorus_domain::shuffle::Algorithm;
use chorus_wire::settings::UserSettingsPatch;

use super::{App, SettingRow, Switch, View};
use crate::config::{Art as ArtChoice, Theme};
use crate::reading::Topic;

impl App {
    /// Turn one of the user's on/off settings around: shown at once, the server's answer follows.
    fn flip(&mut self, which: Switch) {
        let Some(user) = self.settings.user.as_mut() else { return };
        let mut patch = UserSettingsPatch::default();
        let (now, wish) = match which {
            Switch::ShowHidden => (&mut user.show_hidden, &mut patch.show_hidden),
            Switch::LikeOwns => (&mut user.like_owns, &mut patch.like_owns),
            Switch::LbWeeklies => (&mut user.lb_weeklies, &mut patch.lb_weeklies),
        };
        *now = !*now;
        *wish = Some(*now);
        self.services.change_settings(patch);
    }

    /// How this device sounds.
    pub fn sound(&self) -> SoundMenu {
        self.services.sound()
    }

    pub(super) fn open_settings(&mut self) {
        self.show(View::Settings);
        self.services.load_settings();
        self.services.watch_scan();
        self.services.load_deleted();
    }

    /// The shuffler the user picked in Settings (spread before the settings are read).
    pub(super) fn shuffler(&self) -> Algorithm {
        self.settings.user.as_ref().map(|u| u.shuffle_algorithm).unwrap_or_default()
    }

    fn change_art(&mut self, forward: bool) {
        let all = [
            ArtChoice::Auto,
            ArtChoice::Sixel,
            ArtChoice::Kitty,
            ArtChoice::Iterm2,
            ArtChoice::Halfblocks,
            ArtChoice::Off,
        ];
        let i = all.iter().position(|a| *a == self.config.art).unwrap_or(0);
        let n = all.len();
        self.config.art = all[if forward { (i + 1) % n } else { (i + n - 1) % n }];
        self.say("cover art: takes effect at the next start".into());
        self.services.save_config(self.config.clone());
    }

    pub(super) fn change_setting(&mut self, forward: bool) {
        let Some(row) = self.settings.list.selected().and_then(|i| SettingRow::ALL.get(i)).copied() else { return };
        match row {
            SettingRow::Quality(net) => {
                let Some(user) = self.settings.user.as_mut() else {
                    return self.say("the settings haven't been read yet".into());
                };
                let now = user.stream_quality;
                let value = account_settings::step(net.of(now), forward);
                // Shown at once; the server's answer (or a refusal) follows.
                user.stream_quality = match net {
                    Net::Wifi => StreamQuality { wifi: value, ..now },
                    Net::Mobile => StreamQuality { mobile: value, ..now },
                };
                self.services.set_quality(now, net, value);
            }
            SettingRow::DeviceQuality => {
                let Some(Ok(now)) = self.settings.device else {
                    return self.say("this device's quality needs the server (not read yet)".into());
                };
                let next = account_settings::step_device(now, forward);
                // Shown at once; the server's answer (or a refusal) follows.
                self.settings.device = Some(Ok(next));
                self.services.set_device_quality(next);
            }
            SettingRow::Switch(which) => self.flip(which),
            SettingRow::Shuffler => {
                let Some(user) = self.settings.user.as_mut() else { return };
                user.shuffle_algorithm = account_settings::step_algorithm(user.shuffle_algorithm, forward);
                let a = user.shuffle_algorithm;
                // Shuffle already on keeps its order; the next `r` uses the new shuffler.
                self.services.set_shuffle_algorithm(a);
            }
            SettingRow::CopyPreference => {
                let Some(Ok(rules)) = &self.settings.copy_rules else { return };
                self.services.set_copy_preference(chorus_client_core::copy_rules::step(rules, forward));
            }
            SettingRow::Sound(knob) => self.services.change_sound(knob.stepped(&self.sound(), forward)),
            SettingRow::Art => self.change_art(forward),
            SettingRow::Accent => {
                self.config.accent_from_cover = !self.config.accent_from_cover;
                self.services.save_config(self.config.clone());
            }
            SettingRow::Theme => {
                self.config.theme = match self.config.theme {
                    Theme::Dark => Theme::Light,
                    Theme::Light => Theme::Dark,
                };
                self.services.save_config(self.config.clone());
            }
            SettingRow::Mouse => self.set_mouse(!self.config.mouse),
            SettingRow::Scrobbling => self.open_accounts(),
            SettingRow::Imports => self.open_imports(),
            SettingRow::Scan => self.services.start_scan(),
            SettingRow::DeletedImports => self.open_deleted(),
            SettingRow::MetadataSources => self.open_reading(Topic::Sources, "Metadata sources".into()),
        }
    }
}
