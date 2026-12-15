use super::*;

impl State {
    pub(super) fn selected_playlist(&self) -> Option<&crate::domain::Playlist> {
        match self.listing() {
            Some(Listing { items: Items::Playlists(playlists), selected, .. }) if self.focus == Focus::List => {
                playlists.get(*selected)
            }
            _ => None,
        }
    }

    /// The id of my playlist whose videos are on screen.
    pub(crate) fn my_playlist_open(&self) -> Option<&str> {
        match self.listing() {
            Some(Listing { kind: ListKind::MyPlaylist(id), .. }) if self.active == 0 => Some(id),
            _ => None,
        }
    }

    pub(super) fn ask_remove_from_playlist(&mut self) {
        let Some(playlist) = self.my_playlist_open().map(str::to_owned) else { return };
        let Some(video) = self.selected_video() else { return };
        let (video, title) = (video.id.clone(), video.title.clone());
        self.confirm = Some(Confirm::RemoveFromPlaylist { playlist, video, title });
    }

    pub(super) fn youtube_later(&mut self) -> Vec<Effect> {
        let Some(video) = self.selected_video() else { return Vec::new() };
        let (video, title) = (video.id.clone(), video.title.clone());
        if !self.logged_in() {
            self.status = self
                .tr(
                    "Sin sesión: l lo guarda en el Ver después de tubetui",
                    "Not logged in: l saves it to tubetui's own Watch later",
                )
                .into();
            return Vec::new();
        }
        self.status = format!("{} {title}…", self.tr("Guardando en YouTube:", "Saving on YouTube:"));
        vec![Effect::EditPlaylist { playlist: "WL".into(), video, title, add: true }]
    }

    pub(super) fn playlist_edited(&mut self, playlist: String, video: String, title: String, added: bool, result: Result<(), String>) {
        if let Err(e) = result {
            self.status = format!("{}: {e}", self.tr("No se pudo cambiar la lista", "Couldn't change the list"));
            return;
        }
        self.status = match added {
            true => format!("✓ {} {title}", self.tr("En Ver más tarde de YouTube:", "In YouTube's Watch later:")),
            false => format!("✓ {} {title}", self.tr("Quitado de la lista:", "Removed from the list:")),
        };
        if added {
            return;
        }
        for listing in &mut self.stack {
            if matches!(&listing.kind, ListKind::MyPlaylist(id) if *id == playlist)
                && let Items::Videos(videos) = &mut listing.items
            {
                videos.retain(|v| v.id != video);
                listing.selected = listing.selected.min(videos.len().saturating_sub(1));
            }
        }
    }

    /// The list on screen is "My playlists": a channel's or a search's aren't mine to delete.
    pub(crate) fn my_playlists_shown(&self) -> bool {
        self.opened == Some(Section::MisListas) && self.stack.len() == 1
    }

    pub(super) fn ask_delete_playlist(&mut self) {
        if !self.my_playlists_shown() {
            return;
        }
        let Some(playlist) = self.selected_playlist() else { return };
        // Liked videos and Watch later are YouTube's own: they can't go.
        if matches!(playlist.id.as_str(), "LL" | "WL") {
            self.status = self
                .tr("Esa lista es de YouTube: no se puede borrar", "That list is YouTube's: it can't be deleted")
                .into();
            return;
        }
        let (id, title) = (playlist.id.clone(), playlist.title.clone());
        self.confirm = Some(Confirm::DeletePlaylist { id, title });
    }

    pub(super) fn playlist_deleted(&mut self, id: String, title: String, result: Result<(), String>) {
        if let Err(error) = result {
            self.status = format!("❌ {} {title}: {error}", self.tr("No se pudo borrar", "Could not delete"));
            return;
        }
        for listing in &mut self.stack {
            if let Items::Playlists(playlists) = &mut listing.items {
                playlists.retain(|p| p.id != id);
                listing.selected = listing.selected.min(playlists.len().saturating_sub(1));
            }
        }
        self.status = format!("🗑 {} {title}", self.tr("Lista borrada:", "Playlist deleted:"));
    }

    pub(super) fn open_playlist(&mut self, playlist: crate::domain::Playlist) -> Vec<Effect> {
        let title = playlist.name(self.lang()).to_owned();
        // "Liked videos" is changed by liking, not by editing the list.
        let kind = match self.my_playlists_shown() && playlist.id != "LL" {
            true => ListKind::MyPlaylist(playlist.id.clone()),
            false => ListKind::Plain,
        };
        let effects = self.load(Source::Playlist(playlist.id), title, Filter::None, true, kind);
        if let Some(pending) = &mut self.pending {
            pending.keep_shorts = true;
        }
        effects
    }
}
