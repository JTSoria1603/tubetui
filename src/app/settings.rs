use super::*;

impl State {
    /// Current value of a setting, for the settings screen.
    pub fn setting_value(&self, setting: Setting) -> String {
        let player = &self.config.player;
        let lang = self.lang();
        match setting {
            Setting::Browser | Setting::Logout => self.session_label(),
            Setting::ImportCookies | Setting::Refresh | Setting::EditFile => String::new(),
            Setting::Language => {
                let mode = language_label(player.language, lang);
                match player.language {
                    Language::Original => mode.into(),
                    _ => format!("{mode} · {}", language_name(&player.sub_lang, lang)),
                }
            }
            Setting::SubLang => language_name(&player.sub_lang, lang),
            Setting::Quality => format!("{}p", player.max_height),
            Setting::FastPlayback => {
                let (es, en) = on_off(player.fast);
                self.tr(es, en).into()
            }
            Setting::VideoMode => match player.mode {
                PlayerMode::Auto => self.tr("automático (integrado en kitty)", "automatic (embedded in kitty)").into(),
                PlayerMode::Embedded => self.tr("integrado", "embedded").into(),
                PlayerMode::Window => self.tr("ventana aparte", "separate window").into(),
                PlayerMode::Overlay => {
                    self.tr("superpuesto: ventana sobre la app (X11)", "overlay: a window over the app (X11)").into()
                }
            },
            Setting::BackgroundAudio => {
                if player.background_audio {
                    self.tr("sigue sonando", "keeps playing").into()
                } else {
                    self.tr("se pausa", "pauses").into()
                }
            }
            Setting::SponsorBlock => {
                let (es, en) = on_off(player.sponsorblock);
                self.tr(es, en).into()
            }
            Setting::Voice => match player.voice.as_str() {
                "" => self.tr("no (con T a mano)", "no (with T by hand)").into(),
                code => voice_name(code, lang).into(),
            },
            Setting::RestoreTabs => {
                let (es, en) = on_off(self.config.ui.restore_tabs);
                self.tr(es, en).into()
            }
            Setting::OneVideo => {
                let (es, en) = on_off(player.one_video);
                self.tr(es, en).into()
            }
            Setting::Keys => match self.config.keys.len() {
                0 => self.tr("ninguno", "none").into(),
                n => n.to_string(),
            },
            Setting::Autoplay => {
                let (es, en) = on_off(player.autoplay);
                self.tr(es, en).into()
            }
            Setting::SyncYoutubeHistory => {
                let (es, en) = on_off(player.sync_youtube_history);
                self.tr(es, en).into()
            }
            Setting::AppLang => lang.name().into(),
            Setting::Icons => self.config.ui.icons.as_str().into(),
            Setting::Theme => self.config.ui.theme.name().into(),
            Setting::Border => match self.config.ui.border {
                Border::Rounded => self.tr("redondeados", "rounded"),
                Border::Plain => self.tr("rectos", "plain"),
                Border::Double => self.tr("dobles", "double"),
                Border::Thick => self.tr("gruesos", "thick"),
            }
            .into(),
            Setting::Thumbnails => {
                let (es, en) = on_off(self.config.ui.thumbnails);
                self.tr(es, en).into()
            }
            Setting::Mouse => {
                let (es, en) = on_off(self.config.ui.mouse);
                self.tr(es, en).into()
            }
            Setting::Splash => {
                let (es, en) = on_off(self.config.ui.splash);
                self.tr(es, en).into()
            }
            Setting::UpdateNow => match &self.update {
                Some(update) => format!("{} {}", self.tr("hay la", "new:"), update.version),
                None => env!("CARGO_PKG_VERSION").into(),
            },
            Setting::AutoUpdate => {
                let (es, en) = on_off(self.config.ui.auto_update);
                self.tr(es, en).into()
            }
            Setting::Rollback => String::new(),
            Setting::CheckUpdates => {
                let (es, en) = on_off(self.config.ui.check_updates);
                self.tr(es, en).into()
            }
            Setting::SystemCheck => match &self.system {
                None => String::new(),
                Some((_, checks)) if checks.iter().any(|c| c.tool.required() && !c.ok()) => {
                    self.tr("falta algo necesario", "something needed is missing").into()
                }
                Some((_, checks)) if checks.iter().all(Check::ok) => self.tr("todo instalado", "all installed").into(),
                Some(_) => self.tr("lo necesario está", "the essentials are there").into(),
            },
            Setting::HideWatched => {
                let (es, en) = on_off(self.config.ui.hide_watched);
                self.tr(es, en).into()
            }
            Setting::HideRelated => {
                let (es, en) = on_off(self.config.ui.hide_related);
                self.tr(es, en).into()
            }
            Setting::HideComments => {
                let (es, en) = on_off(self.config.ui.comments_hidden());
                self.tr(es, en).into()
            }
            Setting::HideShorts => {
                let (es, en) = on_off(self.config.ui.hide_shorts);
                self.tr(es, en).into()
            }
            Setting::NotifyNew => {
                let (es, en) = on_off(self.config.ui.notify_new);
                self.tr(es, en).into()
            }
            Setting::FavoritesFirst => {
                let (es, en) = on_off(self.config.ui.favorites_first);
                self.tr(es, en).into()
            }
            Setting::Results => self.config.search.results.to_string(),
            Setting::PreferCodec => codec_name(&player.prefer_codec, lang).into(),
            Setting::SearchStart => match self.search_start() {
                SearchStart::All => self.tr("todo", "everything"),
                SearchStart::Videos => self.tr("videos", "videos"),
                SearchStart::Channels => self.tr("canales", "channels"),
                SearchStart::Playlists => self.tr("listas", "playlists"),
            }
            .into(),
            Setting::KeepHistory => {
                let (es, en) = on_off(self.config.ui.keep_history);
                self.tr(es, en).into()
            }
            Setting::FxStartup | Setting::FxPages | Setting::FxDialogs => {
                let mut effects = self.config.effects.clone();
                let on = effect_flag(&mut effects, setting).is_some_and(|(_, on)| *on);
                let (es, en) = on_off(on);
                self.tr(es, en).into()
            }
            Setting::VideoDirs => dirs_label(&self.config.media.video_dirs, "~/Videos", lang),
            Setting::MusicDirs => dirs_label(&self.config.media.music_dirs, "~/Música", lang),
            Setting::DownloadDir => match self.config.download.dir.as_str() {
                "" => "~/Videos".into(),
                dir => dir.into(),
            },
            Setting::DiscoverTopics => match self.config.search.topics.as_slice() {
                [] => self.tr("ninguno", "none").into(),
                topics => topics.join(", "),
            },
            Setting::Invidious => match self.config.search.invidious.as_str() {
                "" => self.tr("no", "off").into(),
                instance => instance.into(),
            },
            Setting::Proxy => match self.config.network.proxy.trim() {
                "" => self.tr("ninguno", "none").into(),
                proxy => hide_password(proxy),
            },
        }
    }
}

/// A proxy address as shown on screen: `user:password@host` without the password.
fn hide_password(proxy: &str) -> String {
    let Some((login, host)) = proxy.rsplit_once('@') else { return proxy.into() };
    let Some((scheme, login)) = login.split_once("://") else { return proxy.into() };
    match login.split_once(':') {
        Some((user, _)) => format!("{scheme}://{user}:***@{host}"),
        None => proxy.into(),
    }
}

fn dirs_label(dirs: &[String], default: &str, lang: Lang) -> String {
    if dirs.is_empty() { format!("{default} ({})", lang.pick("del sistema", "system")) } else { dirs.join(", ") }
}

/// The `[effects]` key and flag behind an animation setting.
pub(super) fn effect_flag(effects: &mut EffectsConfig, setting: Setting) -> Option<(&'static str, &mut bool)> {
    match setting {
        Setting::FxStartup => Some(("startup", &mut effects.startup)),
        Setting::FxPages => Some(("pages", &mut effects.pages)),
        Setting::FxDialogs => Some(("dialogs", &mut effects.dialogs)),
        _ => None,
    }
}

/// "sí"/"no" in both languages.
fn on_off(on: bool) -> (&'static str, &'static str) {
    if on { ("sí", "on") } else { ("no", "off") }
}

/// The language a voice translation goes to.
pub fn voice_name(code: &str, lang: Lang) -> &'static str {
    match code {
        "ru" => lang.pick("ruso", "Russian"),
        _ => lang.pick("inglés", "English"),
    }
}

pub fn language_label(language: Language, lang: Lang) -> &'static str {
    let (es, en) = match language {
        Language::Subtitles => ("original + subtítulos", "original + subtitles"),
        Language::Original => ("original, sin subtítulos", "original, no subtitles"),
        Language::Dubbed => ("audio doblado", "dubbed audio"),
    };
    lang.pick(es, en)
}
