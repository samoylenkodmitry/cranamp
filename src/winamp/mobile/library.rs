//! A touch library over the player's existing playlist. Metadata and artwork come from the background library index.
use super::*;

use super::chrome::{self, MUSIC};
mod playlists;
mod scroll;

#[derive(Clone, Debug, PartialEq)]
enum Sheet {
    None,
    Add,
    Manage,
    Sort,
    Track(TrackTarget),
    Remove(Removal),
    Import,
    Address(bool),
    Browse,
}

#[derive(Clone, Debug, PartialEq)]
struct TrackTarget {
    playlist: Rc<Vec<Track>>,
    index: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct Removal {
    playlist: Rc<Vec<Track>>,
    indices: Vec<usize>,
}

/// Appending scan results keeps these indices valid. Replacing or reordering the
/// playlist invalidates a pending action, so it cannot affect a different track.
fn unchanged_prefix(before: &[Track], after: &[Track]) -> bool {
    after.starts_with(before)
}

#[derive(Clone, Debug, Default, PartialEq)]
enum LibraryView {
    #[default]
    Tracks,
    Albums,
    Album(String),
    Playlists,
    Playlist(u64),
    AddToPlaylist(u64),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct LibraryUi {
    saved: playlists::Ui,
    view: MutableState<LibraryView>,
    query: TextFieldState,
    search_focused: MutableState<bool>,
    last_query: MutableState<String>,
    address: TextFieldState,
    editing: MutableState<bool>,
    sheet: MutableState<Sheet>,
    notice: MutableState<String>,
    browse: MutableState<Browse>,
    list: LazyListState,
}

#[composable]
pub(super) fn rememberLibraryUi() -> LibraryUi {
    cranpose_core::remember(|| LibraryUi {
        saved: playlists::Ui::new(),
        view: cranpose_core::mutableStateOf(LibraryView::Tracks),
        query: TextFieldState::new(""),
        search_focused: cranpose_core::mutableStateOf(false),
        last_query: cranpose_core::mutableStateOf(String::new()),
        address: TextFieldState::new(""),
        editing: cranpose_core::mutableStateOf(false),
        sheet: cranpose_core::mutableStateOf(Sheet::None),
        notice: cranpose_core::mutableStateOf(String::new()),
        browse: cranpose_core::mutableStateOf(Browse::default()),
        list: LazyListState::new(0, 0.0),
    })
    .with(|ui| *ui)
}

// The system folder picker cannot choose folders in Tailscale's Files
// location, so the Browse sheet lists Taildrive itself.
const BROWSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// A WebDAV folder that the Browse sheet lists or opens.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NetworkFolder {
    pub(super) name: String,
    pub(super) address: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Listing {
    #[default]
    Loading,
    Ready(Vec<NetworkFolder>),
    Failed(String),
}

/// The folders from where browsing started to the folder shown, and what
/// that folder holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Browse {
    pub(super) trail: Vec<NetworkFolder>,
    pub(super) listing: Listing,
    // Tells a listing that arrives late which folder it belongs to.
    pub(super) generation: u64,
}

impl Browse {
    pub(super) fn start(&mut self, root: NetworkFolder) {
        self.trail = vec![root];
        self.reload();
    }

    pub(super) fn enter(&mut self, folder: NetworkFolder) {
        self.trail.push(folder);
        self.reload();
    }

    pub(super) fn up(&mut self) {
        if self.trail.len() > 1 {
            self.trail.pop();
            self.reload();
        }
    }

    pub(super) fn path(&self) -> String {
        self.trail
            .iter()
            .map(|folder| folder.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn reload(&mut self) {
        self.listing = Listing::Loading;
        self.generation = self.generation.wrapping_add(1);
    }
}

/// The subfolders among `entries`, by name without regard to case.
pub(super) fn subfolders(entries: Vec<cranpose_services::ContentEntry>) -> Vec<NetworkFolder> {
    let mut folders: Vec<NetworkFolder> = entries
        .into_iter()
        .filter_map(|entry| match entry {
            cranpose_services::ContentEntry::Folder(folder) => {
                let metadata = folder.metadata();
                Some(NetworkFolder {
                    name: metadata.name,
                    address: metadata.identifier,
                })
            }
            cranpose_services::ContentEntry::File(_) => None,
        })
        .filter(|folder| !folder.name.is_empty())
        .collect();
    folders.sort_by_cached_key(|folder| folder.name.to_lowercase());
    folders
}

fn browse_from(ui: LibraryUi, address: String) {
    let address = network_folder_address(&address);
    let name = if address == TAILDRIVE {
        "Taildrive".to_owned()
    } else {
        address.clone()
    };
    ui.browse
        .update(|browse| browse.start(NetworkFolder { name, address }));
    list_browsed(ui);
}

fn list_browsed(ui: LibraryUi) {
    let browse = ui.browse.get_non_reactive();
    let Some(folder) = browse.trail.last().cloned() else {
        return;
    };
    let generation = browse.generation;
    cranpose_core::spawn_ui_task(async move {
        let listing = match cranpose_services::WebDavFolder::new(
            &folder.address,
            cranpose_services::default_http_client(),
        ) {
            Err(error) => Listing::Failed(error.to_string()),
            Ok(handle) => {
                let handle = handle.handle();
                let listed =
                    futures_lite::future::race(async { Some(handle.entries().await) }, async {
                        cranpose_core::delay(BROWSE_TIMEOUT).await;
                        None
                    })
                    .await;
                match listed {
                    Some(Ok(entries)) => Listing::Ready(subfolders(entries)),
                    Some(Err(error)) => Listing::Failed(error.to_string()),
                    None => {
                        Listing::Failed("The folder did not answer within 10 seconds.".to_owned())
                    }
                }
            }
        };
        ui.browse.update(|browse| {
            if browse.generation == generation {
                browse.listing = listing;
            }
        });
    });
}

#[derive(Default)]
struct FilterCache {
    playlist: Option<Rc<Vec<Track>>>,
    query: String,
    revision: u64,
    rows: Rc<Vec<usize>>,
    summary: String,
    albums: Rc<Vec<crate::library::Album>>,
}

impl FilterCache {
    fn project(&mut self, playlist: &Rc<Vec<Track>>, query: &str) -> Rc<Vec<usize>> {
        let changed = self
            .playlist
            .as_ref()
            .is_none_or(|old| !Rc::ptr_eq(old, playlist));
        let revision = crate::library::revision().value();
        let metadata_changed = self.revision != revision;
        if changed || self.query != query || metadata_changed {
            self.revision = revision;
            let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
            self.rows = Rc::new(
                playlist
                    .iter()
                    .enumerate()
                    .filter_map(|(index, track)| {
                        let matches = terms.is_empty() || {
                            let haystack = format!(
                                "{} {} {} {} {}",
                                track.title,
                                crate::library::title(track),
                                crate::library::artist(track),
                                crate::library::record(track).album.unwrap_or_default(),
                                track.path.as_deref().unwrap_or("")
                            )
                            .to_lowercase();
                            terms.iter().all(|term| haystack.contains(term))
                        };
                        matches.then_some(index)
                    })
                    .collect(),
            );
            self.albums = Rc::new(crate::library::albums(playlist, &self.rows));
            self.query = query.to_owned();
        }
        if changed || metadata_changed {
            self.summary = library_summary(playlist);
            self.playlist = Some(playlist.clone());
        }
        self.rows.clone()
    }
}

fn library_summary(tracks: &[Track]) -> String {
    let count = tracks.len();
    let label = if count == 1 { "track" } else { "tracks" };
    let mut total = 0.;
    for track in tracks {
        let Some(seconds) = crate::library::duration(track).filter(|s| s.is_finite() && *s > 0.)
        else {
            return format!("{count} {label}");
        };
        total += seconds;
    }
    if total > 0. {
        format!("{count} {label} · {}", format_duration_compact(total))
    } else {
        format!("{count} {label}")
    }
}

pub(super) fn track_subtitle(track: &Track) -> String {
    crate::library::artist(track)
}

/// Move by index, preserving the exact current occurrence even with duplicate paths.
fn move_track(state: &mut WinampState, from: usize, to: usize) -> bool {
    let len = state.playlist.len();
    if from >= len || to >= len || from == to {
        return false;
    }
    let remap = |index: usize| {
        if index == from {
            to
        } else if from < to && index > from && index <= to {
            index - 1
        } else if to < from && index >= to && index < from {
            index + 1
        } else {
            index
        }
    };
    let tracks = playlist_tracks_mut(state);
    let moved = tracks.remove(from);
    tracks.insert(to, moved);
    state.current_index = state.current_index.map(remap);
    state
        .selected_indices
        .iter_mut()
        .for_each(|index| *index = remap(*index));
    state.selection_anchor = state.selection_anchor.map(remap);
    state.playlist_last_click_index = None;
    state
        .shuffle_order
        .iter_mut()
        .for_each(|index| *index = remap(*index));
    normalize_playlist_selection(state);
    state.status = "Playlist order updated".into();
    true
}

fn play_next(state: &mut WinampState, index: usize) {
    if index >= state.playlist.len() || state.current_index == Some(index) {
        return;
    }
    let destination = state
        .current_index
        .map_or(0, |current| current + usize::from(index > current));
    move_track(state, index, destination);
    if state.shuffle {
        state.shuffle_order.retain(|item| *item != destination);
        let at = state
            .current_index
            .and_then(|current| state.shuffle_order.iter().position(|item| *item == current))
            .map_or(0, |at| at + 1);
        state.shuffle_order.insert(at, destination);
    }
    state.status = "Track queued next".into();
}

fn toggle_selection(player: MutableState<WinampState>, index: usize) {
    player.update(|state| {
        if index >= state.playlist.len() {
            return;
        }
        if state.selected_indices.contains(&index) {
            state.selected_indices.retain(|item| *item != index);
        } else {
            state.selected_indices.push(index);
        }
        normalize_playlist_selection(state);
    });
}

#[composable]
pub(super) fn LibraryScreen(player: MutableState<WinampState>, ui: LibraryUi) {
    if matches!(
        ui.view.get(),
        LibraryView::Playlists | LibraryView::Playlist(_) | LibraryView::AddToPlaylist(_)
    ) {
        playlists::Screen(player, ui);
        return;
    }
    use cranpose_coroflow::StateFlowCollect;
    let _revision = crate::library::revision().collectAsState().get();
    let focus = cranpose_ui::local_focus_manager().current();
    cranpose_services::BackHandler(ui.editing.get(), move || ui.editing.set(false));
    cranpose_services::BackHandler(ui.sheet.get() != Sheet::None, move || {
        ui.sheet.set(Sheet::None)
    });
    cranpose_services::BackHandler(matches!(ui.view.get(), LibraryView::Album(_)), move || {
        ui.view.set(LibraryView::Albums);
        ui.list.scroll_to_item(0, 0.0);
    });
    let snapshot = player.get();
    let query = ui.query.text();
    let cache = cranpose_core::remember(|| RefCell::new(FilterCache::default()));
    let rows = cache.with(|cell| cell.borrow_mut().project(&snapshot.playlist, &query));
    let rows = if let LibraryView::Album(key) = ui.view.get() {
        cache.with(|cell| {
            Rc::new(
                cell.borrow()
                    .albums
                    .iter()
                    .find(|a| a.key == key)
                    .map(|a| a.tracks.clone())
                    .unwrap_or_default(),
            )
        })
    } else {
        rows
    };
    let summary = if matches!(ui.view.get(), LibraryView::Album(_)) {
        format!(
            "{} {}",
            rows.len(),
            if rows.len() == 1 { "track" } else { "tracks" }
        )
    } else {
        cache.with(|cell| cell.borrow().summary.clone())
    };
    let current_view = ui.view.get();
    let current_query = query.clone();
    let current_cache = cache.clone();
    cranpose_core::LaunchedEffect(
        (current_view.clone(), _revision, query.clone()),
        async move |_| {
            let LibraryView::Album(key) = &current_view else {
                return;
            };
            if !current_query.trim().is_empty() {
                return;
            }
            let replacement = current_cache.with(|cell| {
                let data = cell.borrow();
                if data.albums.iter().any(|album| &album.key == key) {
                    return None;
                }
                let folder = key.split_once('\n').map(|(folder, _)| folder);
                let mut matches = data
                    .albums
                    .iter()
                    .filter(|album| album.key.split_once('\n').map(|(folder, _)| folder) == folder);
                let first = matches.next();
                Some(
                    if let Some(album) = first.filter(|_| matches.next().is_none()) {
                        LibraryView::Album(album.key.clone())
                    } else {
                        LibraryView::Albums
                    },
                )
            });
            if let Some(view) = replacement {
                ui.view.set(view);
            }
        },
    );
    let changed_query = query.clone();
    cranpose_core::LaunchedEffect(query.clone(), async move |_| {
        if ui.last_query.get_non_reactive() != changed_query {
            ui.last_query.set(changed_query);
            ui.list.scroll_to_item(0, 0.0);
        }
    });
    let colors = liquid_colors();
    BoxWithConstraints(
        Modifier::empty()
            .fill_max_size()
            .background(colors.background),
        move |scope| {
            let width = scope.max_width().0.min(760.0);
            let compact = scope.max_height().0 < 560.0;
            let cache = cache.clone();
            let rows = rows.clone();
            let snapshot = snapshot.clone();
            let summary = summary.clone();
            let query = query.clone();
            Box(
                Modifier::empty()
                    .size_points(width, scope.max_height().0)
                    .absolute_offset((scope.max_width().0 - width) * 0.5, 0.0),
                BoxSpec::default(),
                move || {
                    let cache = cache.clone();
                    let rows = rows.clone();
                    let snapshot = snapshot.clone();
                    let summary = summary.clone();
                    let query = query.clone();
                    let has_selection = !snapshot.selected_indices.is_empty();
                    Column(
                        Modifier::empty().fill_max_size(),
                        ColumnSpec::default(),
                        move || {
                            let cache_header = cache.clone();
                            let summary = summary.clone();
                            let snapshot_header = snapshot.clone();
                            let rows_header = rows.clone();
                            let query_header = query.clone();
                            Column(
                                Modifier::empty().fill_max_width().padding_each(
                                    20.0,
                                    if compact { 8.0 } else { 14.0 },
                                    20.0,
                                    8.0,
                                ),
                                ColumnSpec::default().vertical_arrangement(
                                    LinearArrangement::SpacedBy(if compact { 6.0 } else { 8.0 }),
                                ),
                                move || {
                                    let cache_title = cache_header.clone();
                                    let summary = summary.clone();
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::default()
                                            .vertical_alignment(VerticalAlignment::CenterVertically)
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            )),
                                        move || {
                                            let cache = cache_title.clone();
                                            let summary = summary.clone();
                                            Column(
                                                Modifier::empty().weight(1.0),
                                                ColumnSpec::default(),
                                                move || {
                                                    chrome::Label(
                                                        Modifier::empty(),
                                                        match ui.view.get() {
                                                            LibraryView::Album(key) => {
                                                                cache.with(|cell| {
                                                                    cell.borrow()
                                                                        .albums
                                                                        .iter()
                                                                        .find(|a| a.key == key)
                                                                        .map(|a| a.title.clone())
                                                                        .unwrap_or_else(|| {
                                                                            "Album".into()
                                                                        })
                                                                })
                                                            }
                                                            _ => "Library".into(),
                                                        },
                                                        if compact { 26.0 } else { 28.0 },
                                                        colors.label,
                                                        FontWeight::SEMI_BOLD,
                                                    );
                                                    if !compact {
                                                        Text(
                                                            summary.clone(),
                                                            Modifier::empty(),
                                                            settings_text_style(
                                                                14.0,
                                                                colors.secondary_label,
                                                            ),
                                                        );
                                                    }
                                                },
                                            );
                                            GlassIconButton(
                                                Modifier::empty().content_description("Add music"),
                                                GlassButtonSpec::prominent(),
                                                48.0,
                                                move || ui.sheet.set(Sheet::Add),
                                                icons::PLUS,
                                            );
                                            GlassIconButton(
                                                Modifier::empty()
                                                    .content_description("Library options"),
                                                GlassButtonSpec::glass(),
                                                48.0,
                                                move || ui.sheet.set(Sheet::Manage),
                                                icons::MORE_HORIZ,
                                            );
                                        },
                                    );
                                    let has_query = !query_header.is_empty();
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::default().vertical_alignment(
                                            VerticalAlignment::CenterVertically,
                                        ),
                                        move || {
                                            LiquidSearchField(
                                                Modifier::empty().weight(1.0).on_focus_changed(
                                                    move |state| {
                                                        ui.search_focused.set(state.has_focus())
                                                    },
                                                ),
                                                ui.query,
                                                LiquidSearchFieldSpec {
                                                    placeholder: Some(
                                                        "Search your playlist".into(),
                                                    ),
                                                    on_glass: false,
                                                    ..Default::default()
                                                },
                                            );
                                            if has_query {
                                                GlassIconButton(
                                                    Modifier::empty()
                                                        .content_description("Clear search"),
                                                    GlassButtonSpec::plain(),
                                                    44.0,
                                                    move || {
                                                        set_text_field_text(&ui.query, "");
                                                        focus.clear_focus();
                                                    },
                                                    icons::CLOSE,
                                                );
                                            }
                                            if has_query || ui.search_focused.get() {
                                                GlassButton(
                                                    Modifier::empty()
                                                        .height(44.0)
                                                        .content_description("Finish search"),
                                                    GlassButtonSpec::plain(),
                                                    move || {
                                                        focus.clear_focus();
                                                    },
                                                    || {
                                                        GlassButtonLabel(
                                                            "Done".into(),
                                                            GlassButtonSpec::plain(),
                                                        )
                                                    },
                                                );
                                            }
                                        },
                                    );
                                    LibraryTabs(ui);
                                    if ui.view.get() != LibraryView::Albums {
                                        let selected = snapshot_header.selected_indices.len();
                                        let count = rows_header.len();
                                        let all = snapshot_header.playlist.len();
                                        let visible = rows_header.clone();
                                        Row(
                                            Modifier::empty().fill_max_width().height(44.0),
                                            RowSpec::default()
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                )
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                ),
                                            move || {
                                                let label = if ui.editing.get() {
                                                    format!("{selected} selected")
                                                } else if matches!(
                                                    ui.view.get(),
                                                    LibraryView::Album(_)
                                                ) {
                                                    format!(
                                                        "{count} {}",
                                                        if count == 1 { "track" } else { "tracks" }
                                                    )
                                                } else if count != all {
                                                    format!("{count} of {all} tracks")
                                                } else {
                                                    "All tracks".into()
                                                };
                                                if matches!(ui.view.get(), LibraryView::Album(_)) {
                                                    GlassIconButton(
                                                        Modifier::empty()
                                                            .content_description("Back to albums"),
                                                        GlassButtonSpec::plain(),
                                                        44.0,
                                                        move || {
                                                            ui.view.set(LibraryView::Albums);
                                                            ui.list.scroll_to_item(0, 0.0);
                                                        },
                                                        chrome::BACK,
                                                    );
                                                }
                                                OneLine(
                                                    Modifier::empty().weight(1.0),
                                                    label,
                                                    16.0,
                                                    colors.label,
                                                );
                                                if ui.editing.get() {
                                                    let visible = visible.clone();
                                                    SmallAction(
                                                        "Select results",
                                                        GlassButtonSpec::plain(),
                                                        move || {
                                                            player.update(|s| {
                                                                set_playlist_selection(
                                                                    s,
                                                                    visible.iter().copied(),
                                                                )
                                                            })
                                                        },
                                                    );
                                                    SmallAction(
                                                        "Done",
                                                        GlassButtonSpec::glass(),
                                                        move || ui.editing.set(false),
                                                    );
                                                } else {
                                                    GlassIconButton(
                                                        Modifier::empty()
                                                            .content_description("Sort playlist"),
                                                        GlassButtonSpec::plain(),
                                                        44.0,
                                                        move || ui.sheet.set(Sheet::Sort),
                                                        icons::FILTER,
                                                    );
                                                    SmallAction(
                                                        "Select",
                                                        GlassButtonSpec::plain(),
                                                        move || {
                                                            player.update(|s| {
                                                                set_playlist_selection(s, [])
                                                            });
                                                            ui.editing.set(true);
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    }
                                    let notice = ui.notice.get();
                                    let status = if notice.is_empty() {
                                        if crate::library::indexing()
                                            && !snapshot_header.status.starts_with("Scanning")
                                        {
                                            "Reading album information…".into()
                                        } else {
                                            snapshot_header.status.clone()
                                        }
                                    } else {
                                        notice
                                    };
                                    if !status.is_empty()
                                        && !status.starts_with("Restored ")
                                        && !matches!(
                                            status.as_str(),
                                            "Stopped" | "Playing" | "Paused"
                                        )
                                    {
                                        OneLine(
                                            Modifier::empty().fill_max_width(),
                                            status,
                                            13.0,
                                            colors.secondary_label,
                                        );
                                    }
                                },
                            );
                            let cache = cache.clone();
                            let rows_list = rows.clone();
                            let snapshot_list = Rc::new(snapshot.clone());
                            let empty = snapshot.playlist.is_empty();
                            let empty_result = rows.is_empty();
                            let query_empty = query.trim().is_empty();
                            Box(
                                Modifier::empty()
                                    .fill_max_width()
                                    .weight(1.0)
                                    .clip_to_bounds(),
                                BoxSpec::default(),
                                move || {
                                    if ui.view.get() == LibraryView::Albums && !empty_result {
                                        AlbumList(
                                            player,
                                            ui,
                                            cache.with(|cell| cell.borrow().albums.clone()),
                                        );
                                    } else if empty_result {
                                        EmptyLibrary(ui, empty && query_empty);
                                    } else {
                                        let rows = rows_list.clone();
                                        let snapshot = snapshot_list.clone();
                                        scroll::List(
                                            Modifier::empty()
                                                .fill_max_size()
                                                .content_description("Library tracks"),
                                            ui.list,
                                            cranpose_ui::LazyColumnSpec::default().content_padding(
                                                cranpose_ui::PaddingValues {
                                                    start: 12.0,
                                                    end: 12.0,
                                                    bottom: chrome::bottom_inset(&snapshot)
                                                        + if ui.editing.get() {
                                                            64.0
                                                        } else {
                                                            12.0
                                                        },
                                                    ..Default::default()
                                                },
                                            ),
                                            rows.len(),
                                            60.5,
                                            move |scope| {
                                                let rows = rows.clone();
                                                let keys = rows.clone();
                                                let snapshot = snapshot.clone();
                                                scope.items(
                                                    LazyItems::new(rows.len())
                                                        .key(move |row| keys[row] as u64),
                                                    move |row| {
                                                        LibraryRow(
                                                            player,
                                                            ui,
                                                            snapshot.clone(),
                                                            rows[row],
                                                        )
                                                    },
                                                );
                                            },
                                        );
                                    }
                                },
                            );
                        },
                    );
                    if ui.editing.get() && has_selection {
                        let bottom =
                            (scope.max_height().0 - chrome::bottom_inset(&player.get()) - 64.0)
                                .max(0.0);
                        Box(
                            Modifier::empty()
                                .absolute_offset(20.0, bottom)
                                .size_points(width - 40.0, 52.0),
                            BoxSpec::default(),
                            move || {
                                Row(
                                    Modifier::empty().fill_max_size(),
                                    RowSpec::default()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.)),
                                    move || {
                                        GlassButton(
                                            Modifier::empty()
                                                .weight(1.)
                                                .height(52.)
                                                .content_description("Add selected to playlist"),
                                            GlassButtonSpec::glass(),
                                            move || {
                                                let s = player.get_non_reactive();
                                                let tracks = s
                                                    .selected_indices
                                                    .iter()
                                                    .filter_map(|&i| s.playlist.get(i).cloned())
                                                    .collect();
                                                ui.saved.choose(Rc::new(tracks));
                                            },
                                            || {
                                                GlassButtonLabel(
                                                    "Add to playlist".into(),
                                                    GlassButtonSpec::glass(),
                                                )
                                            },
                                        );
                                        GlassButton(
                                            Modifier::empty()
                                                .weight(1.)
                                                .height(52.)
                                                .content_description("Remove selected tracks"),
                                            GlassButtonSpec::glass()
                                                .with_content_color(colors.destructive),
                                            move || {
                                                let s = player.get_non_reactive();
                                                ui.sheet.set(Sheet::Remove(Removal {
                                                    playlist: s.playlist,
                                                    indices: s.selected_indices,
                                                }));
                                            },
                                            move || {
                                                GlassButtonLabel(
                                                    "Remove selected".into(),
                                                    GlassButtonSpec::destructive(),
                                                )
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    }
                },
            );
        },
    );
    if ui.sheet.get() != Sheet::None {
        LibrarySheet(player, ui);
    }
    playlists::Sheet(player, ui);
}

#[composable]
pub(super) fn PlaylistEffects(player: MutableState<WinampState>, ui: LibraryUi) {
    playlists::Effects(player, ui.saved);
}

#[composable]
fn OneLine(modifier: Modifier, text: String, size: f32, color: Color) {
    BasicText(
        text,
        modifier,
        settings_text_style(size, color),
        TextOverflow::Ellipsis,
        false,
        1,
        1,
    );
}

#[composable]
fn SmallAction(label: &'static str, spec: GlassButtonSpec, action: impl Fn() + 'static) {
    GlassButton(
        Modifier::empty().height(44.0).content_description(label),
        spec.clone(),
        action,
        move || GlassButtonLabel(label.into(), spec.clone()),
    );
}

#[composable]
fn LibraryRow(
    player: MutableState<WinampState>,
    ui: LibraryUi,
    snapshot: Rc<WinampState>,
    index: usize,
) {
    use cranpose_coroflow::StateFlowCollect;
    let _revision = crate::library::revision().collectAsState().get();
    let track = snapshot.playlist[index].clone();
    let title = crate::library::title(&track);
    let subtitle = track_subtitle(&track);
    let duration = playlist_duration_text(crate::library::duration(&track)).unwrap_or_default();
    let current = snapshot.current_index == Some(index);
    let selected = ui.editing.get() && snapshot.selected_indices.contains(&index);
    let editing = ui.editing.get();
    let colors = liquid_colors();
    let target = TrackTarget {
        playlist: snapshot.playlist.clone(),
        index,
    };
    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(10.)
            .background(if selected || current {
                colors.accent.with_alpha(0.08)
            } else {
                Color::TRANSPARENT
            }),
        ColumnSpec::default(),
        move || {
            let title = title.clone();
            let subtitle = subtitle.clone();
            let track = track.clone();
            let duration = duration.clone();
            let target = target.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .height(60.)
                    .padding_symmetric(4., 4.),
                RowSpec::default().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let title = title.clone();
                    let subtitle = subtitle.clone();
                    let track = track.clone();
                    let label = format!(
                        "{} track {}: {title}",
                        if editing {
                            if selected {
                                "Deselect"
                            } else {
                                "Select"
                            }
                        } else {
                            "Play"
                        },
                        index + 1
                    );
                    Row(
                        Modifier::empty()
                            .weight(1.)
                            .fill_max_height()
                            .content_description(label)
                            .clickable(move |_| {
                                if editing {
                                    toggle_selection(player, index);
                                } else {
                                    ui.notice.set(String::new());
                                    start_track(player, index);
                                }
                            }),
                        RowSpec::default()
                            .vertical_alignment(VerticalAlignment::CenterVertically)
                            .horizontal_arrangement(LinearArrangement::SpacedBy(10.)),
                        move || {
                            if editing {
                                Box(
                                    Modifier::empty().size_points(28., 44.),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || {
                                        icons::Icon(
                                            if selected {
                                                icons::CHECK
                                            } else {
                                                "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 2a8 8 0 1 1 0 16 8 8 0 0 1 0-16z"
                                            },
                                            None,
                                            22.,
                                            if selected {
                                                colors.accent
                                            } else {
                                                colors.tertiary_label
                                            },
                                        );
                                    },
                                );
                            }
                            chrome::Artwork(track.clone(), 44.);
                            let title = title.clone();
                            let subtitle = subtitle.clone();
                            Column(
                                Modifier::empty().weight(1.),
                                ColumnSpec::default()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(4.)),
                                move || {
                                    chrome::Label(
                                        Modifier::empty().fill_max_width(),
                                        title.clone(),
                                        14.,
                                        if current { colors.accent } else { colors.label },
                                        if current {
                                            FontWeight::SEMI_BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        },
                                    );
                                    chrome::Label(
                                        Modifier::empty().fill_max_width(),
                                        subtitle.clone(),
                                        12.,
                                        colors.secondary_label,
                                        FontWeight::NORMAL,
                                    );
                                },
                            );
                        },
                    );
                    if !editing {
                        chrome::Label(
                            Modifier::empty().padding_symmetric(5., 0.),
                            duration.clone(),
                            11.,
                            colors.secondary_label,
                            FontWeight::NORMAL,
                        );
                        let target = target.clone();
                        GlassIconButton(
                            Modifier::empty()
                                .content_description(format!("Track {} options", index + 1)),
                            GlassButtonSpec::plain(),
                            44.,
                            move || ui.sheet.set(Sheet::Track(target.clone())),
                            icons::MORE_HORIZ,
                        );
                    }
                },
            );
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(58., 0., 4., 0.),
                BoxSpec::default(),
                chrome::Divider,
            );
        },
    );
}

#[composable]
fn EmptyLibrary(ui: LibraryUi, empty: bool) {
    let colors = liquid_colors();
    let scroll = cranpose_ui::rememberScrollState!(0.0);
    Column(
        Modifier::empty()
            .fill_max_width()
            .vertical_scroll(scroll, false)
            .padding_each(28.0, 20.0, 28.0, NAV_HEIGHT),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(14.0)),
        move || {
            icons::Icon(
                if empty { MUSIC } else { icons::SEARCH },
                None,
                40.0,
                colors.accent,
            );
            Text(
                if empty {
                    "Add your music"
                } else {
                    "No matching tracks"
                },
                Modifier::empty(),
                settings_text_style(24.0, colors.label),
            );
            Text(
                if empty {
                    "Choose files or a folder to start your playlist. Your music stays in its original location."
                } else {
                    "Try another title, artist, or folder name."
                },
                Modifier::empty().fill_max_width(),
                settings_text_style(15.0, colors.secondary_label),
            );
            if empty {
                GlassAction("Add music to Library", move || ui.sheet.set(Sheet::Add));
            } else {
                GlassAction("Show all tracks", move || {
                    set_text_field_text(&ui.query, "")
                });
            }
        },
    );
}

#[composable]
fn LibrarySheet(player: MutableState<WinampState>, ui: LibraryUi) {
    let sheet = rememberLiquidSheetState(true);
    LiquidModalBottomSheet(
        sheet,
        move || ui.sheet.set(Sheet::None),
        move || {
            // Each folder listing opens at the top, where its actions are.
            let listing = ui.browse.get().generation;
            cranpose_core::key(listing, || {
                scroll::SheetColumn(move || {
                    SheetContents(player, ui);
                    chrome::Divider();
                    GlassButton(
                        Modifier::empty()
                            .fill_max_width()
                            .height(48.)
                            .content_description("Cancel"),
                        GlassButtonSpec::plain(),
                        move || ui.sheet.set(Sheet::None),
                        || GlassButtonLabel("Cancel".into(), GlassButtonSpec::plain()),
                    );
                });
            });
        },
    );
}

#[composable]
fn SheetContents(player: MutableState<WinampState>, ui: LibraryUi) {
    use cranpose_coroflow::StateFlowCollect;
    let _revision = crate::library::revision().collectAsState().get();
    let colors = liquid_colors();
    match ui.sheet.get() {
        Sheet::None => {}
        Sheet::Add => {
            Heading("Add music");
            Text(
                "Play directly from the files you choose.",
                Modifier::empty(),
                settings_text_style(15.0, colors.secondary_label),
            );
            SheetAction("Choose audio files", move || {
                ui.notice.set(String::new());
                ui.sheet.set(Sheet::None);
                add_audio_files(player);
            });
            SheetAction("Choose a music folder", move || {
                ui.notice.set(String::new());
                ui.sheet.set(Sheet::None);
                add_audio_folder(player);
            });
            SheetAction("Add an audio URL", move || {
                set_text_field_text(&ui.address, "");
                ui.sheet.set(Sheet::Address(false));
            });
            SheetAction("Open a network folder", move || {
                set_text_field_text(&ui.address, "");
                ui.sheet.set(Sheet::Address(true));
            });
            SheetAction("Browse Taildrive folders", move || {
                ui.notice.set(String::new());
                ui.sheet.set(Sheet::Browse);
                browse_from(ui, TAILDRIVE.to_owned());
            });
        }
        Sheet::Manage => {
            Heading("Playlist options");
            SheetAction("Save current queue", move || {
                ui.sheet.set(Sheet::None);
                ui.saved
                    .name_playlist(None, player.get_non_reactive().playlist);
            });
            SheetAction("Sort tracks", move || ui.sheet.set(Sheet::Sort));
            SheetAction("Import a playlist", move || ui.sheet.set(Sheet::Import));
            if !player.get().playlist.is_empty() {
                SheetAction("Export playlist", move || {
                    ui.notice.set(String::new());
                    ui.sheet.set(Sheet::None);
                    export_playlist(player);
                });
                SheetAction("Remove duplicates", move || {
                    let s = player.get_non_reactive();
                    let indices = duplicate_playlist_indices(&s.playlist);
                    if indices.is_empty() {
                        ui.notice.set("No duplicate tracks found".into());
                        ui.sheet.set(Sheet::None);
                    } else {
                        ui.sheet.set(Sheet::Remove(Removal {
                            playlist: s.playlist,
                            indices,
                        }));
                    }
                });
                SheetAction("Clear playlist", move || {
                    let s = player.get_non_reactive();
                    ui.sheet.set(Sheet::Remove(Removal {
                        indices: (0..s.playlist.len()).collect(),
                        playlist: s.playlist,
                    }));
                });
            }
        }
        Sheet::Sort => {
            Heading("Sort playlist");
            for (label, field) in [
                ("Track title", PlaylistSortField::Title),
                ("Artist", PlaylistSortField::Artist),
                ("File name", PlaylistSortField::FileName),
                ("Folder", PlaylistSortField::Path),
                ("Duration", PlaylistSortField::Duration),
            ] {
                SheetAction(label, move || {
                    player.update(|s| {
                        sort_playlist_tracks_by_field(s, field);
                    });
                    ui.notice.set(format!("Sorted by {}", label.to_lowercase()));
                    ui.sheet.set(Sheet::None);
                    ui.list.scroll_to_item(0, 0.0);
                });
            }
        }
        Sheet::Track(target) => {
            let Some(track) = target.playlist.get(target.index) else {
                return;
            };
            let track = track.clone();
            let to_save = track.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(0., 10.),
                RowSpec::default()
                    .vertical_alignment(VerticalAlignment::CenterVertically)
                    .horizontal_arrangement(LinearArrangement::SpacedBy(14.)),
                move || {
                    chrome::Artwork(track.clone(), 56.);
                    let track = track.clone();
                    Column(
                        Modifier::empty().weight(1.),
                        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(5.)),
                        move || {
                            BasicText(
                                crate::library::title(&track),
                                Modifier::empty().fill_max_width(),
                                {
                                    let mut style = settings_text_style(18., colors.label);
                                    style.span_style.font_weight =
                                        Some(cranpose_ui::text::FontWeight(600));
                                    style
                                },
                                TextOverflow::Ellipsis,
                                true,
                                2,
                                1,
                            );
                            chrome::Label(
                                Modifier::empty().fill_max_width(),
                                track_subtitle(&track),
                                13.,
                                colors.secondary_label,
                                FontWeight::NORMAL,
                            );
                        },
                    );
                },
            );
            chrome::Divider();
            SheetAction("Add to saved playlist", move || {
                ui.sheet.set(Sheet::None);
                ui.saved.choose(Rc::new(vec![to_save.clone()]));
            });
            for (label, action) in [
                ("Play now", 0),
                ("Play next", 1),
                ("Move up", 2),
                ("Move down", 3),
                ("Remove from playlist", 4),
            ] {
                if action == 4 {
                    chrome::Divider();
                }
                if (action == 2 && target.index == 0)
                    || (action == 3 && target.index + 1 == target.playlist.len())
                {
                    continue;
                }
                let target = target.clone();
                SheetAction(label, move || {
                    let s = player.get_non_reactive();
                    if !unchanged_prefix(&target.playlist, &s.playlist) {
                        ui.notice
                            .set("Playlist changed. Choose the track again.".into());
                        ui.sheet.set(Sheet::None);
                        return;
                    }
                    ui.sheet.set(Sheet::None);
                    match action {
                        0 => {
                            ui.notice.set(String::new());
                            start_track(player, target.index);
                        }
                        1 => {
                            player.update(|s| play_next(s, target.index));
                            ui.notice.set("Track queued next".into());
                        }
                        2 | 3 => player.update(|s| {
                            move_track(
                                s,
                                target.index,
                                if action == 2 {
                                    target.index - 1
                                } else {
                                    target.index + 1
                                },
                            );
                        }),
                        _ => ui.sheet.set(Sheet::Remove(Removal {
                            playlist: s.playlist,
                            indices: vec![target.index],
                        })),
                    }
                });
            }
        }
        Sheet::Remove(removal) => {
            Heading("Remove tracks?");
            Text(format!("Remove {} track(s) from this playlist? The audio files will stay in their original location.", removal.indices.len()), Modifier::empty().fill_max_width(), settings_text_style(16.0, colors.secondary_label));
            let removal = removal.clone();
            GlassButton(
                Modifier::empty()
                    .fill_max_width()
                    .height(48.0)
                    .content_description("Confirm remove tracks"),
                GlassButtonSpec::destructive(),
                move || {
                    let current = player.get_non_reactive();
                    if unchanged_prefix(&removal.playlist, &current.playlist) {
                        remove_playlist_indices_action(player, removal.indices.clone());
                        ui.editing.set(false);
                        ui.notice.set("Tracks removed from the playlist".into());
                    } else {
                        ui.notice
                            .set("Playlist changed. Select tracks again.".into());
                    }
                    ui.sheet.set(Sheet::None);
                },
                move || GlassButtonLabel("Remove tracks".into(), GlassButtonSpec::destructive()),
            );
        }
        Sheet::Import => {
            Heading("Import playlist");
            Text("Choose an M3U or PLS file. It will replace the current playlist. You can export your current list first from Playlist options.", Modifier::empty().fill_max_width(), settings_text_style(16.0, colors.secondary_label));
            SheetAction("Choose playlist file", move || {
                ui.notice.set(String::new());
                ui.sheet.set(Sheet::None);
                ui.editing.set(false);
                import_playlist(player);
            });
        }
        Sheet::Address(folder) => {
            Heading(if folder {
                "Network folder"
            } else {
                "Audio URL"
            });
            Text(
                if folder {
                    "Enter the WebDAV address of your music folder. It will replace the current playlist."
                } else {
                    "Enter a link to an audio file or stream. It plays at once. A playlist link will replace the current playlist."
                },
                Modifier::empty().fill_max_width(),
                settings_text_style(15.0, colors.secondary_label),
            );
            Text(
                "Address",
                Modifier::empty(),
                settings_text_style(14.0, colors.secondary_label),
            );
            cranpose_ui::BasicTextFieldWithOptions(
                ui.address,
                Modifier::empty()
                    .fill_max_width()
                    .height(48.0)
                    .glass_effect(Glass::regular().shape(LiquidShape::RoundedRect(16.0)))
                    .padding_symmetric(12.0, 12.0)
                    .content_description("Music address"),
                cranpose_ui::BasicTextFieldOptions {
                    text_style: settings_text_style(16.0, colors.label),
                    line_limits: cranpose_ui::TextFieldLineLimits::SingleLine,
                    keyboard_options: cranpose_ui::KeyboardOptions {
                        keyboard_type: cranpose_ui::KeyboardType::Uri,
                        auto_correct: false,
                        ime_action: cranpose_ui::ImeAction::Done,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            if folder {
                SheetAction("Browse folders at this address", move || {
                    let address = ui.address.text().trim().to_owned();
                    ui.sheet.set(Sheet::Browse);
                    browse_from(
                        ui,
                        if address.is_empty() {
                            TAILDRIVE.to_owned()
                        } else {
                            address
                        },
                    );
                });
            }
            SheetAction("Open address", move || {
                let address = ui.address.text().trim().to_owned();
                if address.is_empty() {
                    return;
                }
                ui.notice.set(String::new());
                if folder && above_taildrive_share(&network_folder_address(&address)) {
                    ui.sheet.set(Sheet::Browse);
                    browse_from(ui, address);
                    return;
                }
                ui.sheet.set(Sheet::None);
                if folder {
                    open_network_folder(player, address);
                } else {
                    open_url(player, address);
                }
            });
        }
        Sheet::Browse => {
            let browse = ui.browse.get();
            Heading("Network folder");
            Text(
                browse.path(),
                Modifier::empty().fill_max_width(),
                settings_text_style(15.0, colors.secondary_label),
            );
            if let Some(current) = browse
                .trail
                .last()
                .filter(|folder| !above_taildrive_share(&folder.address))
                .cloned()
            {
                SheetAction("Use this folder", move || {
                    ui.notice.set(String::new());
                    ui.sheet.set(Sheet::None);
                    open_network_folder(player, current.address.clone());
                });
            }
            if browse.trail.len() > 1 {
                SheetAction("Up one folder", move || {
                    ui.browse.update(Browse::up);
                    list_browsed(ui);
                });
            }
            match browse.listing.clone() {
                Listing::Loading => {
                    Text(
                        "Loading folders",
                        Modifier::empty().fill_max_width(),
                        settings_text_style(15.0, colors.secondary_label),
                    );
                }
                Listing::Failed(error) => {
                    Text(
                        format!("{error} Check that Tailscale is connected and that Taildrive shares this folder."),
                        Modifier::empty().fill_max_width(),
                        settings_text_style(15.0, colors.secondary_label),
                    );
                }
                Listing::Ready(folders) => {
                    if folders.is_empty() {
                        Text(
                            "No subfolders here.",
                            Modifier::empty().fill_max_width(),
                            settings_text_style(15.0, colors.secondary_label),
                        );
                    }
                    for folder in folders {
                        chrome::ActionRow(
                            folder.name.clone(),
                            icons::FOLDER,
                            chrome::ActionRole::Default,
                            move || {
                                ui.browse.update(|browse| browse.enter(folder.clone()));
                                list_browsed(ui);
                            },
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../test/unit/winamp/library.rs"]
mod tests;

#[composable]
fn SheetAction(label: impl Into<String>, action: impl Fn() + 'static) {
    let label = label.into();
    let destructive = label.starts_with("Remove") || label.starts_with("Clear");
    let icon = if label == "Play next" {
        "M3 5v14l10-7zM15 6h6v2h-6zM15 11h6v2h-6zM15 16h6v2h-6z"
    } else if label == "Move up" {
        "M11 20V7.8l-5.6 5.6L4 12l8-8 8 8-1.4 1.4L13 7.8V20z"
    } else if label == "Move down" {
        "M11 4v12.2l-5.6-5.6L4 12l8 8 8-8-1.4-1.4-5.6 5.6V4z"
    } else if label == "Export playlist" {
        icons::DOWNLOAD
    } else if destructive {
        chrome::TRASH
    } else if label.starts_with("Play") {
        PLAY_ICON
    } else if label.contains("folder") || label == "Folder" {
        icons::FOLDER
    } else if label.starts_with("Move") || label.starts_with("Sort") {
        icons::LIST
    } else {
        icons::PLUS
    };
    chrome::ActionRow(
        label,
        icon,
        if destructive {
            chrome::ActionRole::Destructive
        } else {
            chrome::ActionRole::Default
        },
        action,
    );
}

#[composable]
fn LibraryTabs(ui: LibraryUi) {
    let colors = liquid_colors();
    let typography = liquid_typography();
    let style = LiquidSegmentedStyle {
        height: 50.,
        track: Color::TRANSPARENT,
        indicator: colors.fill,
        selected_label: colors.accent,
        text: typography.subheadline.clone(),
        ..LiquidSegmentedStyle::system(&colors, &typography)
    };
    ProvideLiquidSegmentedStyle(style, move || {
        LiquidSegmentedControl(
            Modifier::empty()
                .fill_max_width()
                .content_description("Library view")
                .glass_effect(Glass::regular().shape(LiquidShape::Capsule).no_clip()),
            match ui.view.get() {
                LibraryView::Tracks => 0,
                LibraryView::Albums | LibraryView::Album(_) => 1,
                _ => 2,
            },
            move |index| {
                ui.view.set(match index {
                    0 => LibraryView::Tracks,
                    1 => LibraryView::Albums,
                    _ => LibraryView::Playlists,
                });
                set_text_field_text(&ui.query, "");
                ui.editing.set(false);
                ui.list.scroll_to_item(0, 0.0);
            },
            move |segments| {
                for label in ["Tracks", "Albums", "Playlists"] {
                    segments.segment_content(format!("Library {label} tab"), move |selected| {
                        chrome::Label(
                            Modifier::empty(),
                            label,
                            15.,
                            if selected {
                                colors.accent
                            } else {
                                colors.label
                            },
                            if selected {
                                FontWeight::SEMI_BOLD
                            } else {
                                FontWeight::NORMAL
                            },
                        );
                    });
                }
            },
        );
    });
}

#[composable]
fn AlbumList(
    player: MutableState<WinampState>,
    ui: LibraryUi,
    albums: Rc<Vec<crate::library::Album>>,
) {
    let colors = liquid_colors();
    let snapshot = player.get();
    scroll::List(
        Modifier::empty()
            .fill_max_size()
            .content_description("Library albums"),
        ui.list,
        cranpose_ui::LazyColumnSpec::default().content_padding(cranpose_ui::PaddingValues {
            start: 16.,
            end: 16.,
            bottom: chrome::bottom_inset(&snapshot) + 16.,
            ..Default::default()
        }),
        albums.len(),
        86.,
        move |scope| {
            let albums = albums.clone();
            let snapshot = snapshot.clone();
            let keys = albums.clone();
            scope.items(
                LazyItems::new(albums.len()).key(move |i| {
                    use std::hash::{Hash, Hasher};
                    let mut hash = std::collections::hash_map::DefaultHasher::new();
                    keys[i].key.hash(&mut hash);
                    hash.finish()
                }),
                move |i| {
                    let album = albums[i].clone();
                    let key = album.key.clone();
                    let track = snapshot.playlist[album.cover_track].clone();
                    GlassButton(
                        Modifier::empty()
                            .fill_max_width()
                            .height(86.)
                            .padding(6.)
                            .content_description(format!("Open album {}", album.title)),
                        GlassButtonSpec::plain(),
                        move || {
                            ui.view.set(LibraryView::Album(key.clone()));
                            ui.list.scroll_to_item(0, 0.0);
                        },
                        move || {
                            let track = track.clone();
                            let album = album.clone();
                            Row(
                                Modifier::empty().fill_max_size(),
                                RowSpec::default()
                                    .vertical_alignment(VerticalAlignment::CenterVertically)
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(14.)),
                                move || {
                                    chrome::Artwork(track.clone(), 64.);
                                    let album = album.clone();
                                    Column(
                                        Modifier::empty().weight(1.),
                                        ColumnSpec::default()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(4.)),
                                        move || {
                                            chrome::Label(
                                                Modifier::empty(),
                                                album.title.clone(),
                                                17.,
                                                colors.label,
                                                FontWeight::SEMI_BOLD,
                                            );
                                            chrome::Label(
                                                Modifier::empty(),
                                                format!(
                                                    "{} · {} {}",
                                                    album.artist,
                                                    album.tracks.len(),
                                                    if album.tracks.len() == 1 {
                                                        "track"
                                                    } else {
                                                        "tracks"
                                                    }
                                                ),
                                                13.,
                                                colors.secondary_label,
                                                FontWeight::NORMAL,
                                            );
                                        },
                                    );
                                    icons::Icon(chrome::CHEVRON, None, 18., colors.secondary_label);
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}
