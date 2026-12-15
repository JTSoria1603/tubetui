use super::*;

impl Runtime {
    pub(super) fn run(&mut self, terminal: &mut DefaultTerminal) -> anyhow::Result<()> {
        let mut dirty = true;
        let mut was_opening = false;
        let splash_end = Instant::now() + SPLASH;
        while !self.state.quit {
            if self.state.splash && Instant::now() >= splash_end {
                self.state.update(Action::EndSplash);
                dirty = true;
            }
            // Animate the loading indicator.
            match (&self.state.loading, self.loading_since) {
                (Some(_), None) => self.loading_since = Some(Instant::now()),
                (None, Some(_)) => self.loading_since = None,
                _ => {}
            }
            // The video of the active tab still loading: animate its bar, then
            // redraw once more when it starts.
            let opening = self.state.active_tab().and_then(|t| self.players.get(&t.id)).and_then(Player::opening);
            // Each loop waits up to 100 ms for input: one spinner frame.
            if self.loading_since.is_some() || opening.is_some() || was_opening {
                dirty = true;
            }
            was_opening = opening.is_some();
            if self.resized_at.is_some_and(|t| t.elapsed() >= RESIZE_SETTLE) {
                self.resized_at = None;
                self.thumbs.forget();
                dirty = true;
            }
            if self.clear_at.is_some_and(|t| Instant::now() >= t) {
                self.clear_at = None;
                if ui::video_area(&self.state, terminal.size()?.into()).is_none() || self.resized_at.is_some() {
                    self.clear_images();
                    dirty = true;
                }
            }
            if self.thumbs.receive() {
                dirty = true;
            }
            // Every player, so the flags of hidden tabs do not pile up.
            if self.players.values().filter(|p| p.info_changed()).count() > 0 {
                dirty = true;
            }
            // Redraw only on change: every redraw competes with mpv for the terminal.
            if dirty || self.animations.running() {
                let erased;
                let loading = self.loading_since.map(|t| t.elapsed());
                let embedded = self.mode().in_pane();
                // Thumbnails need a terminal with images, whatever the video mode.
                let graphics = self.graphics;
                let thumbnails = graphics.is_some() && self.state.config.ui.thumbnails;
                let playing = self.state.active_tab().and_then(|t| self.players.get(&t.id)).map(Player::info);
                let view = ui::View { embedded, now: now(), loading, opening, thumbnails, playing };
                let t = Instant::now();
                self.animations.observe(&self.state, terminal.size()?.into());
                let painted = (thumbnails && graphics == Some(Graphics::Blocks))
                    .then(|| ui::thumbnail_area(&self.state, terminal.size().unwrap_or_default().into()));
                terminal.draw(|f| {
                    ui::draw(f, &self.state, &view);
                    if let Some(target) = painted {
                        let true_color = std::env::var("COLORTERM")
                            .is_ok_and(|c| c.contains("truecolor") || c.contains("24bit"));
                        self.thumbs.paint(f.buffer_mut(), target, true_color);
                    }
                    self.animations.render(f);
                    ui::terminal_safe(f.buffer_mut());
                })?;
                dbg(|| format!("draw {:?}", t.elapsed()));
                let t = Instant::now();
                self.place_videos(terminal.size()?.into());
                dbg(|| format!("place {:?}", t.elapsed()));
                if thumbnails {
                    let tab = self.state.active_tab();
                    let current = tab.and_then(|t| t.playback.video.as_ref()).map(|v| v.id.as_str());
                    let selected = self.state.picture_selected().map(|(picture, _)| picture);
                    self.thumbs.want(
                        current
                            .into_iter()
                            .chain(selected.as_deref())
                            .chain(self.state.videos_from_selection(THUMBS_AHEAD).iter().map(|v| v.id.as_str())),
                    );
                    if let Some(graphics) = graphics {
                        self.thumbs.set_graphics(graphics, player::cell_size());
                    }
                    erased = self.thumbs.show(ui::thumbnail_area(&self.state, terminal.size()?.into()));
                } else {
                    erased = self.thumbs.show(None);
                }
                dirty = false;
                if erased {
                    // iTerm2 and Sixel images stay until something paints over them.
                    terminal.clear()?;
                    dirty = true;
                }
            }
            self.state.video_window = self.mode() == Mode::Window;
            if self.mode() == Mode::Overlay
                && self.state.active_tab().is_some()
                && self.grid_checked.is_none_or(|t| t.elapsed() >= OVERLAY_FOLLOW)
            {
                self.grid_checked = Some(Instant::now());
                let grid = player::grid_origin(player::cell_size());
                if grid != self.grid {
                    self.grid = grid;
                    dirty = true;
                }
            }
            if self.mouse_on != self.state.config.ui.mouse {
                self.mouse_on = self.state.config.ui.mouse;
                set_mouse(self.mouse_on);
            }
            let mut pending = Vec::new();
            // Animations want about 30 frames a second; otherwise wait longer.
            let wait = if self.animations.running() { FRAME } else { Duration::from_millis(100) };
            if event::poll(wait).context("reading terminal events")? {
                let event = event::read()?;
                if matches!(event, Event::Key(_) | Event::Mouse(_) | Event::Paste(_)) {
                    self.feedback += 1;
                }
                match event {
                    Event::Key(key) => {
                        dbg(|| format!("key {:?} {:?}", key.code, key.kind));
                        pending.extend(self.state.press(key))
                    }
                    Event::Paste(text) => pending.push(Action::Paste(text)),
                    // Another program in front: an overlay would float over it.
                    Event::FocusLost if self.mode() == Mode::Overlay && !player::overlay_has_focus() => {
                        self.away = true;
                        dirty = true;
                    }
                    Event::FocusGained if self.away => {
                        self.away = false;
                        dirty = true;
                    }
                    // Dragging a border: the width follows the pointer, and is saved when it lets go.
                    Event::Mouse(m) if self.state.drag.is_some() => {
                        let screen = terminal.size()?.into();
                        pending.extend(self.state.drag.and_then(|d| Self::dragged(&self.state, screen, d, m)));
                        dirty = true;
                    }
                    Event::Mouse(m) => {
                        let double = m.kind == MouseEventKind::Down(MouseButton::Left) && {
                            let again = self
                                .last_click
                                .is_some_and(|(at, x, y)| at.elapsed() < DOUBLE_CLICK && (x, y) == (m.column, m.row));
                            // A third click starts over.
                            self.last_click = (!again).then(|| (Instant::now(), m.column, m.row));
                            again
                        };
                        let playing = self.state.active_tab().and_then(|t| self.players.get(&t.id)).map(Player::info);
                        let spot = ui::spot(&self.state, playing.as_ref(), terminal.size()?.into(), m.column, m.row);
                        pending.extend(mouse::actions(&self.state, spot, m.kind, double, (m.column, m.row)));
                    }
                    // No `terminal.clear()`: it asks the terminal for the cursor
                    // position and, with kitty busy drawing video, can wait 2 s
                    // and fail. `draw` already resizes and repaints by itself.
                    Event::Resize(..) => {
                        self.resized_at = Some(Instant::now());
                        dirty = true;
                    }
                    _ => {}
                }
            }
            pending.extend(self.rx.try_iter());
            self.state.clock = now();
            let tabs = self.state.tabs_to_keep();
            if tabs != self.kept_tabs {
                // Losing them only means they don't come back.
                let _ = store::save_tabs(&self.paths.tabs, &tabs);
                self.kept_tabs = tabs;
            }
            youtube::speak(self.state.lang());
            pending.extend(self.segments_to_skip());
            pending.extend(self.voices_to_translate());
            self.poll_subs();
            self.ask_size();
            self.ask_prefetch();
            self.players.values_mut().for_each(Player::prefer_written_subtitles);
            self.retry_with_yt_dlp(terminal.size()?.into());
            let screen = terminal.size()?.into();
            let history_generation = self.history_sync.permit(self.state.config.player.sync_youtube_history);
            if history_generation.is_none() {
                self.history_sync.snapshot = None;
            }
            // Players that went away: their tab may stay (details and up next).
            let exited: Vec<TabId> = self
                .players
                .iter_mut()
                .filter_map(|(id, p)| {
                    let wait = history_generation.is_some()
                        && self.videos.get(id).is_some_and(|v| v.history_generation == history_generation);
                    p.ready_to_retire(wait).then_some(*id)
                })
                .collect();
            for id in exited {
                let reached_eof = history_generation.is_some()
                    && self.videos.get(&id).is_some_and(|video| video.history_generation == history_generation)
                    && self.players.get_mut(&id).is_some_and(Player::completed);
                if !reached_eof && self.retry_with_cookies(id, screen) {
                    continue;
                }
                let could_not = self.tr("No se pudo reproducir", "Could not play");
                let player = self.players.get_mut(&id).expect("polled player");
                let info = player.info();
                let error = player.failure().map(|why| format!("{could_not}: {why}"));
                let finished = Self::is_finished(info.position, info.duration);
                let video = self.videos.get(&id);
                let completion = video.and_then(|video| video.completion(reached_eof));
                self.stop(id);
                pending.push(Action::PlayerClosed(id, error, finished));
                pending.extend(completion);
            }
            for action in pending {
                dirty = true;
                if let Action::SessionReady { generation, cookies, subs } = &action {
                    if *generation != self.session_generation {
                        continue;
                    }
                    self.cookies = cookies.clone().filter(|_| subs.is_ok());
                    self.history_sync.epoch.set_source(self.cookies.clone());
                    self.session_pending = false;
                    for effect in std::mem::take(&mut self.waiting_history) {
                        self.perform(effect, terminal)?;
                    }
                }
                if let Action::SubscriptionsRefreshed { generation, .. } = &action
                    && *generation != self.session_generation
                {
                    continue;
                }
                if matches!(action, Action::HistorySyncDone { .. }) && !self.history_sync.done(self.feedback) {
                    continue;
                }
                if let Action::Downloaded { id, .. } = &action {
                    self.downloads.remove(id);
                }
                if let Action::Sized(..) = &action {
                    self.sizing = false;
                }
                if let Action::Prefetched { video, .. } = &action {
                    // A newer prefetch started while this one was fetching.
                    if self.prefetch_inflight.as_deref() != Some(video) {
                        continue;
                    }
                    self.prefetch_inflight = None;
                }
                let sync_enabled = self.state.config.player.sync_youtube_history;
                let previous_status = self.history_sync.job.as_ref().map(|_| self.state.status.clone());
                let effects = self.state.update(action);
                if previous_status.is_some_and(|status| status != self.state.status) {
                    self.feedback += 1;
                }
                if sync_enabled && !self.state.config.player.sync_youtube_history {
                    self.history_sync.invalidate();
                }
                for effect in effects {
                    let t = Instant::now();
                    let name = debug_path()
                        .is_some()
                        .then(|| format!("{effect:?}").chars().take(40).collect::<String>())
                        .unwrap_or_default();
                    self.perform(effect, terminal)?;
                    let elapsed = t.elapsed();
                    dbg(move || format!("effect {name} {elapsed:?}"));
                }
            }
            // Players whose tab is gone (the video ended or mpv failed).
            let gone: Vec<TabId> =
                self.players.keys().filter(|id| !self.state.tabs.iter().any(|t| t.id == **id)).copied().collect();
            for id in gone {
                self.stop(id);
            }
            self.closing.retain(|handle| !handle.is_finished());
            // Leaving fullscreen any way (Esc, another tab, closing) restores the window.
            if self.window_fullscreen && !self.state.fullscreen {
                player::set_window_fullscreen(false);
            }
            self.window_fullscreen = self.state.fullscreen && self.mode().in_pane();
        }
        if self.window_fullscreen {
            player::set_window_fullscreen(false);
        }
        // Where every open video was left, before the players go.
        let stops: Vec<Action> = self.players.keys().filter_map(|id| self.stopped(*id)).collect();
        for action in stops {
            for effect in self.state.update(action) {
                self.perform(effect, terminal)?;
            }
        }
        Ok(())
    }

    /// Checks my channels for new videos now and then, in the background.
    fn poll_subs(&mut self) {
        if Instant::now() < self.next_poll {
            return;
        }
        self.next_poll = Instant::now() + SUBS_POLL;
        let Some(cookies) = self.cookies.clone().filter(|_| self.state.config.ui.notify_new) else { return };
        self.background(move || {
            let result = match youtube::fetch(&youtube::Source::Subscriptions, 30, Some(&cookies)) {
                Ok(Items::Videos(videos)) => Ok(videos),
                Ok(_) => Ok(Vec::new()),
                Err(e) => Err(e.to_string()),
            };
            Action::SubsPolled(result)
        });
    }

    /// Asks yt-dlp what the video looked at weighs, once the selection rests on it.
    fn ask_size(&mut self) {
        if self.sizing {
            return;
        }
        let Some(video) = self.state.size_wanted().cloned() else {
            self.size_wait = None;
            return;
        };
        match &self.size_wait {
            Some((id, since)) if *id == video.id && since.elapsed() >= SIZE_DELAY => {}
            Some((id, _)) if *id == video.id => return,
            _ => {
                self.size_wait = Some((video.id, Instant::now()));
                return;
            }
        }
        self.size_wait = None;
        self.sizing = true;
        let format = player::ytdl_format(&self.state.config.player, Mode::Window);
        let cookies = self.cookies.clone();
        self.background(move || {
            let copy = cookies.and_then(|c| session::JarCopy::new(&c).ok());
            let result = youtube::size(&video.url(), &format, copy.as_ref().map(session::JarCopy::path));
            Action::Sized(video.id, result.map_err(|e| e.to_string()))
        });
    }

    /// Fetches the selected video's details and skips once the selection
    /// rests on it, so playing it feels instant. One fetch at a time.
    fn ask_prefetch(&mut self) {
        if self.prefetch_inflight.is_some() {
            return;
        }
        let Some(video) = self.state.prefetch_wanted().cloned() else {
            self.prefetch_wait = None;
            return;
        };
        match &self.prefetch_wait {
            Some((id, since)) if *id == video.id && since.elapsed() >= SIZE_DELAY => {}
            Some((id, _)) if *id == video.id => return,
            _ => {
                self.prefetch_wait = Some((video.id, Instant::now()));
                return;
            }
        }
        self.prefetch_wait = None;
        self.prefetch_inflight = Some(video.id.clone());
        let cookies = self.cookies.clone();
        let sponsorblock = self.state.config.player.sponsorblock;
        self.background(move || {
            let watch = youtube::watch(&video.id, cookies.as_deref()).map_err(|e| e.to_string());
            let segments = if sponsorblock {
                tubetui::sponsorblock::fetch(&video.id).unwrap_or_default()
            } else {
                Vec::new()
            };
            Action::Prefetched { video: video.id, watch, segments }
        });
    }

    /// Videos playing a SponsorBlock segment not skipped yet.
    fn segments_to_skip(&self) -> Vec<Action> {
        (self.state.tabs.iter().filter(|t| !t.segments.is_empty()))
            .filter_map(|tab| {
                let position = self.players.get(&tab.id)?.info().position?;
                let index = tubetui::sponsorblock::to_skip(&tab.segments, position, &tab.skipped)?;
                Some(Action::SkipSegment(tab.id, index))
            })
            .collect()
    }

    /// Videos whose audio is not in the configured voice language, not
    /// translated yet.
    fn voices_to_translate(&self) -> Vec<Action> {
        let wanted = self.state.config.player.voice.as_str();
        if wanted.is_empty() {
            return Vec::new();
        }
        (self.state.tabs.iter().filter(|t| !t.voice_tried && !t.translating && t.voice.is_none()))
            .filter_map(|tab| {
                let audio = self.players.get(&tab.id)?.info().audio_lang;
                let audio = audio.as_deref().filter(|a| !a.is_empty() && *a != "und")?;
                (!tubetui::config::same_language(audio, wanted)).then_some(Action::AutoVoice(tab.id))
            })
            .collect()
    }

    /// Where the YouTube video of tab `id` is, to resume it later.
    pub(super) fn stopped(&self, id: TabId) -> Option<Action> {
        let info = self.players.get(&id)?.info();
        let video = self.videos.get(&id)?.id.clone();
        let seconds = |s: Option<f64>| s.filter(|s| s.is_finite() && *s >= 0.0).map(|s| s as u32);
        Some(Action::Stopped { video, position: seconds(info.position), duration: seconds(info.duration) })
    }

    /// What the mouse does to a border it is dragging.
    fn dragged(state: &State, screen: Rect, divider: Divider, m: ratatui::crossterm::event::MouseEvent) -> Option<Action> {
        match m.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                ui::drag_width(state, screen, divider, m.column).map(|width| Action::SetWidth(divider, width))
            }
            // A release we never saw (outside the window) must not leave it stuck.
            _ => Some(Action::EndDrag),
        }
    }

    /// The video played to the end, not closed halfway.
    pub(super) fn is_finished(position: Option<f64>, duration: Option<f64>) -> bool {
        match (position, duration) {
            (Some(pos), Some(dur)) if pos.is_finite() && dur.is_finite() && dur > 0.0 && pos >= 30.0 => {
                dur - pos < 30.0 || pos / dur > 0.95
            }
            _ => false,
        }
    }
}
