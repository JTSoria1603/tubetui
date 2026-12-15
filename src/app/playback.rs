use super::*;

impl State {
    pub(super) fn toggle_queue(&mut self) {
        let Some(video) = self.selected_video().cloned() else { return };
        if let Some(i) = self.queue.iter().position(|v| v.id == video.id) {
            self.queue.remove(i);
            self.status = format!("🗑 {}: {}", self.tr("Quitado de la cola", "Removed from the queue"), video.title);
        } else {
            self.status = format!(
                "➕ {} ({}): {}",
                self.tr("En la cola", "Queued"),
                self.queue.len() + 1,
                video.title
            );
            self.queue.push(video);
        }
        self.sync_queue();
    }

    pub(super) fn sync_queue(&mut self) {
        for listing in self.stack.iter_mut().filter(|l| l.kind == ListKind::Queue) {
            listing.items = Items::Videos(self.queue.clone());
            listing.selected = listing.selected.min(self.queue.len().saturating_sub(1));
        }
    }

    pub(super) fn play(&mut self, mut playback: Playback) -> Vec<Effect> {
        if let Some(i) = self.tabs.iter().position(|t| t.playback.queue.first() == playback.queue.first()) {
            self.active = i + 1;
            return Vec::new();
        }
        // Like a TV: the new video takes the place of whatever was playing.
        let mut closed = Vec::new();
        if self.config.player.one_video {
            for id in self.tabs.iter().map(|t| t.id).collect::<Vec<_>>() {
                self.remove_tab(id);
                closed.push(Effect::Close(id));
            }
        }
        if self.tabs.len() >= self.config.ui.max_tabs {
            let (max, close) = (
                self.tr("Máximo de", "At most"),
                self.tr("pestañas: cerrá una con Ctrl+y + x", "tabs: close one with Ctrl+y + x"),
            );
            self.status = format!("{max} {} {close}", self.config.ui.max_tabs);
            return Vec::new();
        }
        let id = TabId(self.next_tab);
        self.next_tab += 1;
        let mut history = Vec::new();
        if let Some(video) = &playback.video {
            playback.start = playback.start.or_else(|| self.resume_at(&video.id));
            if let Some(start) = playback.start {
                self.status = format!("⏯ {} {}", self.tr("Sigue desde", "Resuming at"), clock(start));
            }
            history = self.remember(video.clone(), playback.start);
        }
        self.tabs.push(Tab::new(id, playback.clone()));
        self.active = self.tabs.len();
        let mut effects = closed;
        effects.push(Effect::Open(id, playback.clone()));
        // Details fetched ahead while the selection rested on the video.
        let prefetched = playback.video.as_ref().and_then(|v| self.prefetched.take_if(|p| p.video == v.id));
        let has_prefetch = prefetched.is_some();
        if let Some(video) = &playback.video {
            self.watched.insert(video.id.clone());
            if prefetched.as_ref().is_none_or(|p| p.watch.is_none()) {
                effects.push(Effect::Watch { tab: id, video: video.id.clone() });
            }
            if self.config.ui.keep_history {
                effects.push(Effect::SaveWatched(video.id.clone()));
            }
        }
        if let Some(p) = prefetched {
            if let Some(watch) = p.watch {
                if let Some(rating) = watch.rating {
                    if let Some(video) = &playback.video {
                        self.ratings.insert(video.id.clone(), rating);
                    }
                }
                let token = watch.comments_token.clone();
                if let Some(tab) = self.tabs.last_mut() {
                    tab.watch = Some(watch);
                    tab.segments = p.segments;
                }
                if let Some(token) = token {
                    effects.push(Effect::Comments { tab: id, token });
                }
            } else if let Some(tab) = self.tabs.last_mut() {
                tab.segments = p.segments;
            }
        }
        effects.extend(history);
        if !has_prefetch {
            if let Some(video) = playback.video.as_ref().filter(|_| self.config.player.sponsorblock) {
                effects.push(Effect::Segments { tab: id, video: video.id.clone() });
            }
        }
        effects
    }

    /// Plays the closed video of the active tab again, from where it was left.
    pub(super) fn replay(&mut self) -> Vec<Effect> {
        let resume = self.active_tab().and_then(|t| t.playback.video.as_ref()).and_then(|v| self.resume_at(&v.id));
        let Some(tab) = self.active_tab_mut().filter(|t| t.ended) else { return Vec::new() };
        let retry = std::mem::take(&mut tab.playback_failed);
        tab.ended = false;
        tab.on_related = false;
        tab.skipped.clear();
        tab.playback.start = if retry { resume.or(tab.playback.start) } else { resume };
        let (id, playback) = (tab.id, tab.playback.clone());
        if retry {
            self.status.clear();
        } else if let Some(start) = resume {
            self.status = format!("⏯ {} {}", self.tr("Sigue desde", "Resuming at"), clock(start));
        }
        vec![Effect::Open(id, playback)]
    }

    /// Plays the first unwatched Up next video in the same tab, if any.
    pub(super) fn autoplay(&mut self, id: TabId) -> Option<Vec<Effect>> {
        let index = self.tabs.iter().position(|t| t.id == id)?;
        if self.tabs[index].playback.video.is_none() {
            return None;
        }
        let current = self.tabs[index].playback.video.as_ref().map(|v| v.id.clone());
        let open: Vec<String> =
            self.tabs.iter().filter_map(|t| t.playback.video.as_ref().map(|v| v.id.clone())).collect();
        // What I lined up goes before what YouTube suggests.
        let queued = self.queue.iter().find(|v| Some(&v.id) != current.as_ref() && !open.contains(&v.id)).cloned();
        let next = match queued {
            Some(video) => video,
            None if !self.config.player.autoplay => return None,
            None => self.tabs[index]
                .related_videos()
                .iter()
                .filter(|v| Some(&v.id) != current.as_ref())
                .filter(|v| !open.contains(&v.id))
                .find(|v| !self.watched.contains(&v.id))
                .or_else(|| self.tabs[index].related_videos().first())
                .cloned()?,
        };
        let start = self.resume_at(&next.id);
        let status = format!("▶ {}: {}", self.tr("A continuación", "Up next"), next.title);
        let history = self.remember(next.clone(), start);
        self.watched.insert(next.id.clone());
        let sponsorblock = self.config.player.sponsorblock;
        self.fullscreen = false;
        // Details fetched ahead while the video was up next.
        let prefetched = self.prefetched.take_if(|p| p.video == next.id);
        if let Some(rating) = prefetched.as_ref().and_then(|p| p.watch.as_ref()).and_then(|w| w.rating) {
            self.ratings.insert(next.id.clone(), rating);
        }
        let has_prefetch = prefetched.is_some();
        let (token, watch, segments) = match prefetched {
            Some(p) => (p.watch.as_ref().and_then(|w| w.comments_token.clone()), p.watch, p.segments),
            None => (None, None, Vec::new()),
        };
        let has_watch = watch.is_some();
        let playback = {
            let tab = &mut self.tabs[index];
            tab.playback = Playback::youtube(next.clone());
            tab.playback.start = start;
            tab.related = 0;
            tab.on_related = false;
            tab.skipped.clear();
            tab.comments = None;
            tab.comments_from = 0;
            tab.ended = false;
            tab.watch = watch;
            tab.segments = segments;
            tab.playback.clone()
        };
        self.status = status;
        let mut effects = vec![Effect::Open(id, playback)];
        if has_watch {
            if let Some(token) = token {
                effects.push(Effect::Comments { tab: id, token });
            }
        } else {
            effects.push(Effect::Watch { tab: id, video: next.id.clone() });
        }
        if self.config.ui.keep_history {
            effects.push(Effect::SaveWatched(next.id.clone()));
        }
        effects.extend(history);
        if !has_prefetch && sponsorblock {
            effects.push(Effect::Segments { tab: id, video: next.id });
        }
        Some(effects)
    }

    /// Removes a tab; the active one moves to its right neighbour, like browsers do.
    pub(super) fn remove_tab(&mut self, id: TabId) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(i);
        let index = i + 1;
        if self.active > index {
            self.active -= 1;
        } else if self.active == index {
            self.active = index.min(self.tabs.len());
        }
    }
}
