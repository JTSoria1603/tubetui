use super::*;

impl State {
    pub(super) fn move_selection(&mut self, delta: isize) -> Vec<Effect> {
        let step = |value: usize, len: usize| value.saturating_add_signed(delta).min(len.saturating_sub(1));
        if self.on_related() {
            if let Some(tab) = self.active_tab_mut() {
                tab.related = step(tab.related, tab.related_videos().len());
            }
            return Vec::new();
        }
        match self.focus {
            // One step past an end goes round to the other end; jumps stop there.
            Focus::Menu => {
                let hub = Section::ALL[self.menu].hub().unwrap_or(Hub::Home);
                let at = Hub::ALL.iter().position(|h| *h == hub).unwrap_or(0);
                let next = if delta.abs() == 1 {
                    (at as isize + delta).rem_euclid(Hub::ALL.len() as isize) as usize
                } else {
                    step(at, Hub::ALL.len())
                };
                self.menu = self.entry(Hub::ALL[next]).index();
            }
            Focus::List => {
                if let Some(l) = self.stack.last_mut() {
                    l.selected = step(l.selected, l.items.len());
                }
                return self.more_if_near_the_end();
            }
        }
        Vec::new()
    }

    /// Asks for the next page of a search before the selection reaches its end.
    pub(super) fn more_if_near_the_end(&mut self) -> Vec<Effect> {
        let id = self.next_request;
        let Some(listing) = self.stack.last_mut() else { return Vec::new() };
        if listing.more.is_some() || listing.selected + PREFETCH_ROWS < listing.items.len() {
            return Vec::new();
        }
        let Some(next) = listing.next.clone() else { return Vec::new() };
        listing.more = Some(id);
        self.next_request += 1;
        if listing.kind == ListKind::History {
            return vec![Effect::YoutubeHistory { id, next: Some(next) }];
        }
        vec![Effect::Search { id, query: String::new(), next: Some(next) }]
    }

    pub(super) fn enter(&mut self) -> Vec<Effect> {
        if let Some(prompt) = self.prompt.clone() {
            return self.submit(prompt);
        }
        if self.on_related() {
            let video = self.active_tab().and_then(|t| t.related_videos().get(t.related)).cloned();
            return video.map(|v| self.play(Playback::youtube(v))).unwrap_or_default();
        }
        if self.active_tab().is_some() {
            return self.replay();
        }
        if self.focus == Focus::Menu {
            return self.open_section(Section::ALL[self.menu]);
        }
        let Some(listing) = self.stack.last() else { return Vec::new() };
        let selected = listing.selected;
        match &listing.items {
            Items::Videos(videos) => match videos.get(selected).cloned() {
                Some(video) => self.play(Playback::youtube(video)),
                None => Vec::new(),
            },
            Items::Files(files, kind) => match Playback::local(files, selected, *kind) {
                Some(playback) => self.play(playback),
                None => Vec::new(),
            },
            Items::Channels(channels) => match channels.get(selected).cloned() {
                Some(c) => self.open_channel_list(c.name, c.url),
                None => Vec::new(),
            },
            Items::Playlists(playlists) => match playlists.get(selected).cloned() {
                Some(p) => self.open_playlist(p),
                None => Vec::new(),
            },
            Items::Results(hits) => match hits.get(selected).cloned() {
                Some(Hit::Video(video)) => self.play(Playback::youtube(video)),
                Some(Hit::Channel(c)) => self.open_channel_list(c.name, c.url),
                Some(Hit::Playlist(p)) => self.open_playlist(p),
                None => Vec::new(),
            },
            Items::Profiles(profiles) => match profiles.get(selected).cloned() {
                Some(spec) => {
                    self.config.session.asked = true;
                    let mut effects =
                        vec![Effect::SaveSetting { table: "session", key: "asked", value: SettingValue::Bool(true) }];
                    self.status = if spec.is_empty() {
                        self.tr("Cerrando sesión…", "Logging out…").into()
                    } else {
                        let label = crate::session::label(&spec);
                        let reading = self.tr("Leyendo la sesión de", "Reading the login of");
                        if cfg!(target_os = "linux") && !spec.starts_with("firefox") {
                            // Chromium's cookie key is in the keyring, which may ask to be unlocked.
                            let note = self
                                .tr("puede pedir la contraseña del llavero", "the keyring may ask for its password");
                            format!("{reading} {label}… ({note})")
                        } else {
                            format!("{reading} {label}…")
                        }
                    };
                    effects.extend(self.set_session(spec, String::new()));
                    effects
                }
                None => Vec::new(),
            },
            Items::Downloads(downloads) => match downloads.get(selected).map(|d| &d.state) {
                Some(DownloadState::Done(path)) => {
                    let file = LocalFile {
                        name: path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                        folder: path.parent().map_or_else(String::new, |p| p.display().to_string()),
                        size: std::fs::metadata(path).map_or(0, |m| m.len()),
                        path: path.clone(),
                    };
                    Playback::local(&[file], 0, MediaKind::Video).map(|p| self.play(p)).unwrap_or_default()
                }
                _ => Vec::new(),
            },
            Items::Settings => {
                if let Some(group) = SettingsGroup::ALL.get(selected) {
                    let title = group.label(self.lang()).to_owned();
                    self.stack.push(Listing::new(title, Items::SettingsGroup(*group), ListKind::Settings));
                }
                Vec::new()
            }
            Items::SettingsGroup(group) => match group.settings().get(selected) {
                Some(setting) => self.change_setting(*setting),
                None => Vec::new(),
            },
            Items::About => Vec::new(),
            // Check again, after installing something.
            Items::System => vec![Effect::CheckSystem],
        }
    }

    /// What a menu entry opens: the sub-tab in use if it is one of its own.
    pub fn entry(&self, hub: Hub) -> Section {
        self.opened.filter(|s| s.hub() == Some(hub)).unwrap_or(hub.sections()[0])
    }

    /// The highlighted sub-tab, when the sub-tabs are shown: on Inicio, not
    /// inside a channel or a playlist.
    pub fn sub_tab(&self) -> Option<Section> {
        if self.active != 0 || self.stack.len() > 1 {
            return None;
        }
        let section = match self.prompt {
            Some(Prompt::Videos { .. }) => Section::BuscarVideos,
            Some(Prompt::Channels) => Section::BuscarCanales,
            Some(Prompt::Everything) => Section::BuscarTodo,
            Some(Prompt::Playlists) => Section::BuscarListas,
            Some(_) => return None,
            None => self.opened?,
        };
        section.hub().map(|_| section)
    }

    /// `←` / `→`: the sub-tab beside this one. Without sub-tabs, `←` goes back.
    pub(super) fn switch_sub_tab(&mut self, delta: isize) -> Vec<Effect> {
        // Typing: the arrows switch only an empty search, and never close a box.
        if self.prompt.is_some() && (self.sub_tab().is_none() || !self.query.is_empty()) {
            return Vec::new();
        }
        // Inside a channel they go round its pages (`Esc` leaves).
        if self.active == 0
            && self.focus == Focus::List
            && let Some(Listing { kind: ListKind::Channel(channel), channel_tab, .. }) = self.stack.last()
        {
            let at = ChannelTab::ALL.iter().position(|t| t == channel_tab).unwrap_or(0);
            let to = (at as isize + delta).rem_euclid(ChannelTab::ALL.len() as isize) as usize;
            let channel = channel.clone();
            return self.open_channel_tab(channel, ChannelTab::ALL[to]);
        }
        let Some((current, hub)) = self.sub_tab().and_then(|s| Some((s, s.hub()?))) else {
            if delta < 0 {
                self.back();
            }
            return Vec::new();
        };
        let sections = hub.sections();
        let at = sections.iter().position(|s| *s == current).unwrap_or(0);
        let next = sections[(at as isize + delta).rem_euclid(sections.len() as isize) as usize];
        self.apply(Action::OpenSection(next.index()))
    }

    pub(super) fn open_section(&mut self, section: Section) -> Vec<Effect> {
        self.opened = Some(section);
        let title = section.label(self.lang()).to_owned();
        match section {
            // YouTube's home feed, only my channels; "Descubrir canales" has the rest.
            Section::Inicio if !self.logged_in() => {
                let hint = self
                    .tr("Sin sesión: elegí un navegador en Configuración", "Not logged in: pick a browser in Settings");
                self.status = hint.into();
                Vec::new()
            }
            Section::Inicio if self.home_is_fresh() => {
                let Some((_, mut listing)) = self.home_cache.clone() else { return Vec::new() };
                filter_watched(&mut listing, &self.watched, self.show_watched);
                self.pending = None;
                self.loading = None;
                self.status = format!("{} · {}", listing.title, listing.items.len());
                self.show(listing);
                Vec::new()
            }
            Section::Inicio => {
                let filter = if self.config.ui.home_all { Filter::None } else { Filter::Mine };
                let mut effects = self.load_feed(Source::Recommended, title, filter);
                if let Some(pending) = &mut self.pending {
                    pending.home = true;
                }
                // As many as for my channels only, so "all" is never shorter.
                for effect in &mut effects {
                    if let Effect::Load { limit, .. } = effect {
                        *limit = FILTERED_LIMIT;
                    }
                }
                effects
            }
            Section::Descubrir => self.discover(),
            Section::ParaVos => self.up_next(title),
            Section::DescubrirCanales => self.load_feed(Source::Recommended, title, Filter::NotMine),
            Section::Suscripciones if self.uses_local_channels() => {
                let source = Source::LocalSubscriptions(self.local_channels.clone());
                self.load_feed(source, title, Filter::None)
            }
            Section::Canales if self.uses_local_channels() => {
                let items = Items::Channels(self.local_channels.clone());
                self.show(Listing::new(title, items, ListKind::MyChannels));
                Vec::new()
            }
            Section::Suscripciones => {
                self.fresh_shown = self.fresh.drain(..).map(|v| v.id).collect();
                self.load_feed(Source::Subscriptions, title, Filter::None)
            }
            Section::Canales => self.load(Source::MyChannels, title, Filter::None, false, ListKind::MyChannels),
            Section::MisListas if !self.logged_in() => {
                let hint = self
                    .tr("Sin sesión: elegí un navegador en Configuración", "Not logged in: pick a browser in Settings");
                self.status = hint.into();
                Vec::new()
            }
            Section::MisListas => self.load(Source::MyPlaylists, title, Filter::None, false, ListKind::Plain),
            Section::VerDespues => {
                let items = Items::Videos(self.later.clone());
                self.show(Listing::new(title, items, ListKind::Later));
                Vec::new()
            }
            Section::Cola => {
                let items = Items::Videos(self.queue.clone());
                self.show(Listing::new(title, items, ListKind::Queue));
                Vec::new()
            }
            Section::Historial => {
                let items = Items::Videos(self.history_entries().into_iter().map(|e| e.video).collect());
                let mut listing = Listing::new(title, items, ListKind::History);
                let effects = if self.logged_in() {
                    let id = self.next_request;
                    self.next_request += 1;
                    listing.more = Some(id);
                    self.status = self.tr("Trayendo tu historial de YouTube…", "Fetching your YouTube history…").into();
                    vec![Effect::YoutubeHistory { id, next: None }]
                } else {
                    if self.history.is_empty() {
                        self.status =
                            self.tr("Todavía no viste nada en tubetui", "Nothing watched in tubetui yet").into();
                    }
                    Vec::new()
                };
                self.show(listing);
                effects
            }
            Section::BuscarVideos => {
                self.search_videos();
                Vec::new()
            }
            Section::BuscarCanales => {
                self.start_prompt(Prompt::Channels, String::new());
                Vec::new()
            }
            Section::BuscarTodo => {
                self.start_prompt(Prompt::Everything, String::new());
                Vec::new()
            }
            Section::BuscarListas => {
                self.start_prompt(Prompt::Playlists, String::new());
                Vec::new()
            }
            Section::Descargas => {
                let items = Items::Downloads(self.downloads.clone());
                self.show(Listing::new(title, items, ListKind::Downloads));
                if self.downloads.is_empty() {
                    self.status = self
                        .tr(
                            "Sin descargas: d descarga el video elegido",
                            "No downloads: d downloads the selected video",
                        )
                        .into();
                }
                Vec::new()
            }
            Section::MisVideos => self.scan_media(title, MediaKind::Video),
            Section::MiMusica => self.scan_media(title, MediaKind::Music),
            Section::Configuracion => {
                self.show(Listing::new(title, Items::Settings, ListKind::Settings));
                Vec::new()
            }
            Section::AcercaDe => {
                self.show(Listing::new(title, Items::About, ListKind::Plain));
                Vec::new()
            }
            Section::Salir => self.apply(Action::Quit),
        }
    }

    pub(super) fn back(&mut self) {
        if let Some(prompt) = self.prompt.take() {
            if prompt == Prompt::Filter {
                self.apply_filter("");
            }
            return;
        }
        if self.focus == Focus::List && self.listing().is_some_and(|l| !l.filter.is_empty()) {
            // The filter goes first; the next Esc leaves the list.
            self.apply_filter("");
            return;
        }
        if self.fullscreen {
            self.fullscreen = false;
            return;
        }
        if self.focus == Focus::List {
            if self.stack.len() > 1 {
                self.stack.pop();
            } else if self.sidebar {
                self.focus = Focus::Menu;
            }
        }
    }

    /// Opens the search box; inside a channel the search starts scoped to it.
    /// `/`: a general search. Inside a channel it searches that channel, and
    /// with an Invidious instance set, videos (what the instance is for).
    pub(super) fn search(&mut self) {
        let in_channel =
            self.active == 0 && matches!(self.stack.last(), Some(Listing { kind: ListKind::Channel(_), .. }));
        if in_channel {
            self.search_videos();
            return;
        }
        // Unset, an Invidious instance means videos (what it is for); a choice always wins.
        match self.search_start() {
            SearchStart::All => self.start_prompt(Prompt::Everything, String::new()),
            SearchStart::Videos => self.search_videos(),
            SearchStart::Channels => self.start_prompt(Prompt::Channels, String::new()),
            SearchStart::Playlists => self.start_prompt(Prompt::Playlists, String::new()),
        }
    }

    /// What `/` starts with: my choice, else everything (videos with Invidious).
    pub(super) fn search_start(&self) -> SearchStart {
        self.config.search.start.unwrap_or(if self.config.search.invidious.is_empty() {
            SearchStart::All
        } else {
            SearchStart::Videos
        })
    }

    fn search_videos(&mut self) {
        let channel = match self.stack.last() {
            Some(Listing { kind: ListKind::Channel(c), .. }) if self.active == 0 => Some(c.clone()),
            _ => None,
        };
        let scope = channel.clone().map_or(Scope::All, Scope::Channel);
        self.start_prompt(Prompt::Videos { scope, channel }, String::new());
    }

    pub(super) fn cycle_scope(&mut self) {
        // Narrowing a general search means looking for videos among my channels.
        if self.prompt == Some(Prompt::Everything) {
            self.prompt = Some(Prompt::Videos { scope: Scope::Mine, channel: None });
        } else if let Some(Prompt::Videos { scope, channel }) = &mut self.prompt {
            *scope = match (&*scope, channel) {
                (Scope::All, _) => Scope::Mine,
                (Scope::Mine, Some(c)) => Scope::Channel(c.clone()),
                (Scope::Mine, None) | (Scope::Channel(_), _) => Scope::All,
            };
        }
    }
}
