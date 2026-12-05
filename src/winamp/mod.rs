#![allow(non_snake_case)]
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]
mod about;
mod bitmap_font;
#[cfg(any(target_arch = "wasm32", test))]
mod browser_skins;
pub mod cursors;
mod eq_graph;
mod inline_windows;
mod keys;
mod media_metadata;
mod navigation;
use navigation::Navigation;
#[cfg(not(target_arch = "wasm32"))]
mod mobile;
#[cfg(not(target_arch = "wasm32"))]
pub use mobile::WinampMobileApp;
mod pixel_grid;
mod pixel_text;
mod playlist_size;
mod region_clip;
pub mod skin;
mod sprites;
mod stack_size;
pub mod studio;
mod vis;
use crate::audio::{self, Track};
#[cfg(target_os = "android")]
use cranpose::{rememberAndroidHostWindowState, AndroidHostWindowState};
use cranpose::{rememberWindowState, WindowConfig, WindowModifierExt, WindowState};
use cranpose_core::{self, MutableState};
use cranpose_foundation::lazy::{rememberLazyListState, LazyItems, LazyListScope, LazyListState};
use cranpose_foundation::text::{TextFieldState, TextRange};
use cranpose_foundation::{Modifiers, PointerButton};
use cranpose_ui::text::{FontFamily, ParagraphStyle, TextOverflow, TextUnit};
use cranpose_ui::{
    composable, current_density, Alignment, BasicText, BasicTextField, Box, BoxSpec, Button,
    ButtonSpec, Canvas, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point,
    PointerEventKind, PointerIcon, PointerInputScope, Row, RowSpec, Size, SpanStyle, Text,
    TextStyle, VerticalAlignment,
};
use cranpose_ui::{BoxWithConstraints, BoxWithConstraintsScope};
use cranpose_ui_graphics::{Brush, ImageBitmap, Rect};
use cursors::SkinCursor;
use skin::{load_skin, SkinPalette, VisColor, WinampSkin};
use sprites::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
#[cfg(target_os = "android")]
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
#[cfg(target_os = "android")]
pub(crate) const ANDROID_OVERLAY_INITIAL_X: i32 = 26;
#[cfg(target_os = "android")]
pub(crate) const ANDROID_OVERLAY_INITIAL_Y: i32 = 22;
#[cfg(target_os = "android")]
static ANDROID_FLOATING_OVERLAY_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "android")]
pub fn set_android_floating_overlay_enabled(enabled: bool) {
    ANDROID_FLOATING_OVERLAY_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
    if !enabled {
        set_android_winamp_surface_origin(Point::new(0.0, 0.0));
    }
}
#[cfg(target_os = "android")]
fn android_floating_overlay_enabled() -> bool {
    ANDROID_FLOATING_OVERLAY_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}
#[cfg(target_os = "android")]
fn set_android_winamp_surface_origin(origin: Point) {
    *android_winamp_surface_origin_state()
        .lock()
        .expect("Android player surface origin state poisoned") = origin;
}
#[cfg(target_os = "android")]
fn android_winamp_surface_origin() -> Point {
    *android_winamp_surface_origin_state()
        .lock()
        .expect("Android player surface origin state poisoned")
}
#[cfg(target_os = "android")]
fn android_winamp_surface_origin_state() -> &'static Mutex<Point> {
    static ORIGIN: OnceLock<Mutex<Point>> = OnceLock::new();
    ORIGIN.get_or_init(|| {
        Mutex::new(Point::new(
            ANDROID_OVERLAY_INITIAL_X as f32,
            ANDROID_OVERLAY_INITIAL_Y as f32,
        ))
    })
}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderAutoplay {
    Opening(usize),
    AwaitingAudio(usize),
    Waiting(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PendingPick {
    folder: bool,
    append: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum PendingDocument {
    ImportPlaylist,
    ExportPlaylist(String),
}
#[derive(Clone, Debug)]
struct WinampState {
    closed: bool,
    playback: PlaybackState,
    shuffle: bool,
    repeat: bool,
    eq_visible: bool,
    playlist_visible: bool,
    eq_enabled: bool,
    eq_auto: bool,
    eq_preset_menu_open: bool,
    settings_open: bool,
    studio_open: bool,
    library_open: bool,
    navigation: Navigation,
    main_shaded: bool,
    /// Winamp's main window can be closed on its own, Alt+W, while the
    /// equalizer or the playlist stays open.
    main_visible: bool,
    vis_mode: vis::VisMode,
    pending_resume: Option<(usize, f32)>,
    eq_values: [f32; 11],
    skin_path: Option<String>,
    shuffle_order: Vec<usize>,
    playlist_scroll: f32,
    playlist_visible_rows: usize,
    volume: f32,
    balance: f32,
    position: f32,
    elapsed_seconds: f32,
    duration_seconds: Option<f32>,
    title_marquee_phase: f32,
    status: String,
    playlist: Rc<Vec<Track>>,
    current_index: Option<usize>,
    selected_indices: Vec<usize>,
    selection_anchor: Option<usize>,
    playlist_last_click_index: Option<usize>,
    playlist_last_click_ms: u64,
    playlist_search_visible: bool,
    /// The playlist footer menu standing open, if any.
    playlist_menu: Option<PlaylistFooterMenu>,
    playlist_search_query: String,
    playlist_search_revision: u64,
    url_input_mode: Option<UrlInputMode>,
    url_input_revision: u64,
    pending_document: Option<PendingDocument>,
    pending_pick: Option<PendingPick>,
    folder_scan_revision: u64,
    folder_autoplay: Option<FolderAutoplay>,
    pending_skin_pick: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pending_sync_folder_pick: bool,
}
impl PartialEq for WinampState {
    fn eq(&self, other: &Self) -> bool {
        self.closed == other.closed
            && self.playback == other.playback
            && self.shuffle == other.shuffle
            && self.repeat == other.repeat
            && self.eq_visible == other.eq_visible
            && self.playlist_visible == other.playlist_visible
            && self.eq_enabled == other.eq_enabled
            && self.eq_auto == other.eq_auto
            && self.eq_preset_menu_open == other.eq_preset_menu_open
            && self.settings_open == other.settings_open
            && self.studio_open == other.studio_open
            && self.library_open == other.library_open
            && self.navigation == other.navigation
            && self.main_shaded == other.main_shaded
            && self.main_visible == other.main_visible
            && self.vis_mode == other.vis_mode
            && self.pending_resume == other.pending_resume
            && self.eq_values == other.eq_values
            && self.skin_path == other.skin_path
            && self.shuffle_order == other.shuffle_order
            && self.playlist_scroll == other.playlist_scroll
            && self.playlist_visible_rows == other.playlist_visible_rows
            && self.volume == other.volume
            && self.balance == other.balance
            && self.position == other.position
            && self.elapsed_seconds == other.elapsed_seconds
            && self.duration_seconds == other.duration_seconds
            && self.title_marquee_phase == other.title_marquee_phase
            && self.status == other.status
            && Rc::ptr_eq(&self.playlist, &other.playlist)
            && self.current_index == other.current_index
            && self.selected_indices == other.selected_indices
            && self.selection_anchor == other.selection_anchor
            && self.playlist_last_click_index == other.playlist_last_click_index
            && self.playlist_last_click_ms == other.playlist_last_click_ms
            && self.playlist_search_visible == other.playlist_search_visible
            && self.playlist_menu == other.playlist_menu
            && self.playlist_search_query == other.playlist_search_query
            && self.playlist_search_revision == other.playlist_search_revision
            && self.url_input_mode == other.url_input_mode
            && self.url_input_revision == other.url_input_revision
            && self.pending_document == other.pending_document
            && self.pending_pick == other.pending_pick
            && self.folder_scan_revision == other.folder_scan_revision
            && self.folder_autoplay == other.folder_autoplay
            && self.pending_skin_pick == other.pending_skin_pick
            && self.pending_sync_pick_eq(other)
    }
}
impl WinampState {
    #[cfg(not(target_arch = "wasm32"))]
    fn pending_sync_pick_eq(&self, other: &Self) -> bool {
        self.pending_sync_folder_pick == other.pending_sync_folder_pick
    }
    #[cfg(target_arch = "wasm32")]
    fn pending_sync_pick_eq(&self, _other: &Self) -> bool {
        true
    }
}
impl Default for WinampState {
    fn default() -> Self {
        Self {
            closed: false,
            playback: PlaybackState::Stopped,
            shuffle: false,
            repeat: false,
            eq_visible: true,
            playlist_visible: true,
            eq_enabled: true,
            eq_auto: false,
            eq_preset_menu_open: false,
            settings_open: false,
            studio_open: false,
            library_open: false,
            navigation: Navigation::External,
            main_shaded: false,
            main_visible: true,
            vis_mode: vis::VisMode::default(),
            pending_resume: None,
            eq_values: DEFAULT_EQ_VALUES,
            skin_path: None,
            shuffle_order: Vec::new(),
            playlist_scroll: 0.0,
            playlist_visible_rows: DEFAULT_PLAYLIST_VISIBLE_ROWS,
            volume: 0.72,
            balance: 0.5,
            position: 0.0,
            elapsed_seconds: 0.0,
            duration_seconds: None,
            title_marquee_phase: 0.0,
            status: "Stopped".to_string(),
            playlist: Rc::new(Vec::new()),
            current_index: None,
            selected_indices: Vec::new(),
            selection_anchor: None,
            playlist_last_click_index: None,
            playlist_last_click_ms: 0,
            playlist_search_visible: false,
            playlist_menu: None,
            playlist_search_query: String::new(),
            playlist_search_revision: 0,
            url_input_mode: None,
            url_input_revision: 0,
            pending_document: None,
            pending_pick: None,
            folder_scan_revision: 0,
            folder_autoplay: None,
            pending_skin_pick: false,
            #[cfg(not(target_arch = "wasm32"))]
            pending_sync_folder_pick: false,
        }
    }
}
fn initial_winamp_state() -> WinampState {
    let mut state = load_saved_player_state()
        .map(restore_saved_player_state)
        .unwrap_or_default();
    if state.playlist.is_empty() {
        let tracks = audio::demo_playlist_tracks();
        if !tracks.is_empty() {
            state.current_index = Some(0);
            state.status = format!("Loaded {} Track(s)", tracks.len());
            set_playlist_tracks(&mut state, tracks);
            set_playlist_selection(&mut state, [0]);
        }
    }
    refresh_shuffle_order(&mut state);
    let _ = audio::set_equalizer(state.eq_enabled, state.eq_values);
    let _ = audio::set_balance(state.balance);
    state
}
fn set_playlist_tracks(state: &mut WinampState, tracks: Vec<Track>) {
    state.playlist = Rc::new(tracks);
}
fn playlist_tracks_mut(state: &mut WinampState) -> &mut Vec<Track> {
    Rc::make_mut(&mut state.playlist)
}
thread_local! {
    static PLAYLIST_SCROLL_DRAG_ACTIVE: Cell<bool> = const { Cell::new(false) };
}
fn set_playlist_scroll_drag_active(active: bool) {
    PLAYLIST_SCROLL_DRAG_ACTIVE.with(|dragging| dragging.set(active));
}
fn playlist_scroll_drag_active() -> bool {
    PLAYLIST_SCROLL_DRAG_ACTIVE.with(Cell::get)
}
#[derive(Clone, Copy, PartialEq)]
enum WinampDragTarget {
    Inline(InlineDrag),
    Fixed(Point),
    #[cfg(target_os = "android")]
    AndroidHost {
        position: Point,
        host_window: AndroidHostWindowState,
        overlay_position: MutableState<Point>,
    },
    Native,
    Tearable {
        pane: WinampPane,
        dock: MutableState<WinampDock>,
        offset: Point,
        main_window: WindowState,
        state: WindowState,
    },
    Dockable {
        pane: WinampPane,
        dock: MutableState<WinampDock>,
        main_window: WindowState,
        state: WindowState,
        dock_slots: [Point; 2],
    },
}
/// A window of the player that sits in the main window until it is pulled out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WinampPane {
    Equalizer,
    Playlist,
}

/// Which panes have been pulled out of the main window. A pane that is not
/// here is docked: it is drawn inside the main window rather than in a
/// window of its own.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct WinampDock {
    torn: Vec<WinampPane>,
}
impl WinampDock {
    fn docked(&self, pane: WinampPane) -> bool {
        !self.torn.contains(&pane)
    }
    fn tear(&mut self, pane: WinampPane) {
        if self.docked(pane) {
            self.torn.push(pane);
        }
    }
    fn dock(&mut self, pane: WinampPane) {
        self.torn.retain(|held| *held != pane);
    }
}
/// How far a docked pane's title has to travel before the pane leaves the
/// main window for one of its own, which is far enough that the press that
/// only meant to move the whole stack does not tear anything off it.
const WINAMP_TEAR_REACH: f32 = 18.0;
fn pane_left_the_stack(travel: Point) -> bool {
    travel.x.abs() > WINAMP_TEAR_REACH || travel.y.abs() > WINAMP_TEAR_REACH
}
/// A pane docks when its top edge meets the bottom of the stack, which is the
/// edge the group snaps it to, and it is still over the stack rather than off
/// to one side of it. The stack aligns it once it is in, so the sideways reach
/// is the pane's own width rather than the snap distance.
fn pane_came_back_to_its_slot(origin: Point, slot: Point) -> bool {
    (origin.y - slot.y).abs() <= WINAMP_DOCK_REACH && (origin.x - slot.x).abs() <= MAIN_WIDTH / 2.0
}
/// How near the bottom of the stack a pane has to be put down to go back into
/// it. The group's own snap is a few pixels, which is a distance a hand with a
/// mouse in it misses, so the stack reaches further than the snap does.
const WINAMP_DOCK_REACH: f32 = 24.0;
/// Puts a pane back in the stack when it is let go on the stack's lower edge.
///
/// The decision is taken once, when the button comes up, and never while the
/// pane is being carried. A window in a group is snapped to the edge it meets
/// as it is dragged, so a pane on its way past the stack reports the stack's
/// own edge every other move; docking on those reports puts a pane back the
/// moment it is dragged over the place it came from.
fn dock_a_pane_let_go_on_the_stack(
    pane: WinampPane,
    pane_window: WindowState,
    main_window: WindowState,
    dock_slots: [Point; 2],
    dock: MutableState<WinampDock>,
) {
    let Some(origin) = pane_window.position_non_reactive() else {
        return;
    };
    let Some(home) = main_window.position_non_reactive() else {
        return;
    };
    if dock_slots.into_iter().any(|slot| {
        pane_came_back_to_its_slot(origin, Point::new(home.x + slot.x, home.y + slot.y))
    }) {
        dock.update(|held| held.dock(pane));
    }
}
fn pane_dock_slots(pane: WinampPane, frame: Rect, main_height: f32) -> [Point; 2] {
    let bottom = Point::new(frame.x, frame.y + frame.height);
    let insertion = match pane {
        WinampPane::Equalizer => Point::new(frame.x, frame.y + main_height),
        WinampPane::Playlist => bottom,
    };
    [insertion, bottom]
}
#[derive(Clone, Copy, PartialEq)]
enum WinampCloseAction {
    SetStatus,
    CloseApp,
}
#[derive(Clone, Copy, PartialEq)]
enum WinampWindowSize {
    Fixed(Size),
    State(WindowState),
    Stacked {
        size: Size,
        windows: WinampPeerWindowStates,
        base_scale: f32,
        above: f32,
        side_margin: f32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaylistFooterMenu {
    Add,
    Remove,
    Select,
    Misc,
    List,
}
#[derive(Clone, Copy, PartialEq)]
struct PlaylistScrollHandles {
    list: LazyListState,
    dragging: MutableState<bool>,
    max_start: usize,
    row_height: f32,
}
impl PlaylistScrollHandles {
    fn fraction(self) -> f32 {
        let offset = self.list.first_visible_item_index() as f32 * self.row_height
            + self.list.first_visible_item_scroll_offset();
        if self.max_start == 0 {
            0.0
        } else {
            (offset / (self.max_start as f32 * self.row_height)).clamp(0.0, 1.0)
        }
    }

    fn scroll_to(self, fraction: f32) {
        let row = fraction.clamp(0.0, 1.0) * self.max_start as f32;
        self.list.stop_scroll_animation();
        self.list
            .scroll_to_item(row.floor() as usize, row.fract() * self.row_height);
    }
}
#[derive(Clone, Copy)]
struct PlaylistMenuItem {
    label: &'static str,
    action: fn(MutableState<WinampState>),
}
#[derive(Clone, Copy, PartialEq)]
struct PressableSpriteLayout {
    sprite_x: f32,
    sprite_y: f32,
    hit_area: SpriteRect,
}
#[derive(Clone, Copy)]
struct EqPreset {
    label: &'static str,
    values: [f32; 11],
}
const MAIN_TITLE_DRAG_HIT_AREA: SpriteRect = (16.0, 0.0, 228.0, 14.0);
const EQ_TITLE_DRAG_HIT_AREA: SpriteRect = (0.0, 0.0, 264.0, 14.0);
const MAIN_SKIN_CHOOSER_HIT_AREA: SpriteRect = (249.0, 79.0, 26.0, 33.0);
const CRANAMP_WINAMP_MAIN_TITLE: &str = "Cranamp";
const CRANAMP_WINAMP_EQUALIZER_TITLE: &str = "Cranamp Equalizer";
const CRANAMP_WINAMP_PLAYLIST_TITLE: &str = "Cranamp Playlist";
const CRANAMP_WINAMP_SETTINGS_TITLE: &str = "Cranamp Settings";
const WINAMP_DEFAULT_SCREEN_POSITION: Point = Point { x: 140.0, y: 120.0 };
const TITLE_MARQUEE_CHARS_PER_SECOND: f32 = 2.0;
const VISUALIZER_REFRESH_MS: u64 = 66;
const PLAYLIST_DOUBLE_CLICK_MS: u64 = 500;
const DEFAULT_PLAYLIST_VISIBLE_ROWS: usize = 19;
const PLAYLIST_SCROLL_HIT_PAD_X: f32 = 8.0;
/// The square at the playlist's bottom-right corner that resizes the window.
const PLAYLIST_RESIZE_HANDLE: f32 = 16.0;
/// Where the playlist's visualizer sits in the footer's visualizer panel, and
/// how many of the visualizer's columns the panel shows.
const MINI_VISUALIZER_OFFSET: (f32, f32) = (2.0, 12.0);
const MINI_VISUALIZER_COLUMNS: usize = 72;
const DEFAULT_EQ_VALUES: [f32; 11] = [0.5; 11];
const EQ_ON_BUTTON_HIT_AREA: SpriteRect = (14.0, 18.0, 25.0, 12.0);
const EQ_AUTO_BUTTON_HIT_AREA: SpriteRect = (40.0, 18.0, 32.0, 12.0);
const EQ_PRESETS_BUTTON_HIT_AREA: SpriteRect = (217.0, 18.0, 44.0, 12.0);
const EQ_PRESETS: &[EqPreset] = &[
    EqPreset {
        label: "FLAT",
        values: DEFAULT_EQ_VALUES,
    },
    EqPreset {
        label: "ROCK",
        values: [
            0.5, 0.62, 0.58, 0.44, 0.40, 0.50, 0.60, 0.68, 0.72, 0.70, 0.66,
        ],
    },
    EqPreset {
        label: "POP",
        values: [
            0.5, 0.45, 0.56, 0.62, 0.64, 0.55, 0.45, 0.44, 0.50, 0.55, 0.58,
        ],
    },
    EqPreset {
        label: "DANCE",
        values: [
            0.5, 0.72, 0.68, 0.54, 0.46, 0.46, 0.54, 0.62, 0.68, 0.66, 0.60,
        ],
    },
    EqPreset {
        label: "BASS",
        values: [
            0.5, 0.74, 0.70, 0.64, 0.58, 0.52, 0.48, 0.46, 0.44, 0.43, 0.42,
        ],
    },
    EqPreset {
        label: "TREBLE",
        values: [
            0.5, 0.42, 0.43, 0.44, 0.46, 0.50, 0.56, 0.62, 0.68, 0.70, 0.72,
        ],
    },
    EqPreset {
        label: "VOCAL",
        values: [
            0.5, 0.42, 0.44, 0.50, 0.58, 0.65, 0.64, 0.56, 0.48, 0.45, 0.43,
        ],
    },
    EqPreset {
        label: "CLASSIC",
        values: [
            0.5, 0.56, 0.54, 0.52, 0.50, 0.50, 0.52, 0.56, 0.60, 0.58, 0.56,
        ],
    },
    EqPreset {
        label: "FULL BASS",
        values: [
            0.5, 0.78, 0.76, 0.70, 0.62, 0.56, 0.50, 0.47, 0.45, 0.44, 0.43,
        ],
    },
];
const EQ_PRESET_MENU_X: f32 = 145.0;
const EQ_PRESET_MENU_Y: f32 = 31.0;
const EQ_PRESET_MENU_COLUMN_WIDTH: f32 = 58.0;
const EQ_PRESET_MENU_COLUMNS: usize = 2;
const EQ_PRESET_MENU_ROW_HEIGHT: f32 = 12.0;
const WINAMP_SYSTEM_FONT_SIZE: f32 = 8.25;
const WINAMP_SYSTEM_LINE_HEIGHT: f32 = 10.0;
const WINAMP_PLAYLIST_FONT_SIZE: f32 = 9.25;
const WINAMP_PLAYLIST_LINE_HEIGHT: f32 = 11.0;
const WINAMP_PLAYLIST_ROW_CHAR_WIDTH: f32 = 6.0;
const WINAMP_PLAYLIST_TEXT_X: f32 = 4.0;
const WINAMP_PLAYLIST_TEXT_Y: f32 = 1.0;
const WINAMP_PLAYLIST_SELECTION_HEIGHT: f32 = 11.0;
const WINAMP_PLAYLIST_SELECTION_Y_OFFSET: f32 = 0.0;
const WINAMP_SYSTEM_MARQUEE_CHAR_WIDTH: f32 = 5.0;
#[derive(Clone, Copy, PartialEq)]
struct SystemTextMetrics {
    font_size: f32,
    line_height: f32,
}
const WINAMP_SYSTEM_TEXT_METRICS: SystemTextMetrics = SystemTextMetrics {
    font_size: WINAMP_SYSTEM_FONT_SIZE,
    line_height: WINAMP_SYSTEM_LINE_HEIGHT,
};
const WINAMP_PLAYLIST_TEXT_METRICS: SystemTextMetrics = SystemTextMetrics {
    font_size: WINAMP_PLAYLIST_FONT_SIZE,
    line_height: WINAMP_PLAYLIST_LINE_HEIGHT,
};
fn skin_color(rgba: [u8; 4]) -> Color {
    Color::from_rgba_u8(rgba[0], rgba[1], rgba[2], rgba[3])
}
#[derive(Clone, Copy, PartialEq)]
struct ControlRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
}
impl ControlRect {
    fn new(x: f32, y: f32, width: f32, height: f32, scale: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            scale,
        }
    }
    fn scaled_width(self) -> f32 {
        scaled(self.width, self.scale)
    }
    fn scaled_height(self) -> f32 {
        scaled(self.height, self.scale)
    }
    fn scaled_x(self) -> f32 {
        scaled(self.x, self.scale)
    }
    fn scaled_y(self) -> f32 {
        scaled(self.y, self.scale)
    }
}
type WinampSkinState = MutableState<Result<WinampSkin, String>>;
impl WinampWindowSize {
    fn get(self) -> Size {
        match self {
            Self::Fixed(size) | Self::Stacked { size, .. } => size,
            Self::State(state) => state.size(),
        }
    }
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct WinampTabState {
    player: MutableState<WinampState>,
    detached: MutableState<bool>,
    inline_windows: WinampInlineWindowStates,
    peer_windows: WinampPeerWindowStates,
}
#[derive(Clone, Copy, Eq, PartialEq)]
struct WinampInlineWindowStates {
    main: MutableState<Point>,
    equalizer: MutableState<Point>,
    playlist: MutableState<Point>,
    /// The playlist's size in skin pixels; the other windows keep theirs.
    playlist_size: MutableState<Size>,
}
/// One of the player's windows drawn in a shared canvas.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InlinePane {
    Main,
    Equalizer,
    Playlist,
}
/// A window of the shared canvas being dragged, with the others it lands on
/// and carries along.
#[derive(Clone, Copy, PartialEq)]
struct InlineDrag {
    pane: InlinePane,
    windows: WinampInlineWindowStates,
    player: MutableState<WinampState>,
}
/// What a drag in the shared canvas holds from the press to the release: where
/// in the window it was taken, and the windows travelling with it.
#[derive(Clone, Debug, PartialEq)]
struct InlineDragSession {
    grab: Point,
    followers: Vec<(InlinePane, Point)>,
}
/// Where the preferences keep the places of the windows in a shared canvas.
const INLINE_LAYOUT_KEY: &str = "cranamp.inline-windows";
/// Where the preferences keep the size the playlist was stretched to.
const INLINE_PLAYLIST_SIZE_KEY: &str = "cranamp.inline-playlist-size";
impl WinampInlineWindowStates {
    /// The windows where they were last put down, or stacked from the top
    /// left corner the first time.
    fn saved_or_stacked() -> Self {
        let [main, equalizer, playlist] = cranpose_services::preferences()
            .get(INLINE_LAYOUT_KEY)
            .and_then(|text| inline_windows::decode_positions(&text))
            .unwrap_or([
                Point::new(26.0, 22.0),
                Point::new(26.0, 22.0 + MAIN_HEIGHT),
                Point::new(26.0, 22.0 + MAIN_HEIGHT + EQ_HEIGHT),
            ]);
        let playlist_size = playlist_size::classic(
            cranpose_services::preferences()
                .get(INLINE_PLAYLIST_SIZE_KEY)
                .and_then(|text| inline_windows::decode_size(&text))
                .unwrap_or(Size::new(PLAYLIST_WIDTH, PLAYLIST_HEIGHT)),
        );
        Self {
            main: cranpose_core::mutableStateOf(main),
            equalizer: cranpose_core::mutableStateOf(equalizer),
            playlist: cranpose_core::mutableStateOf(playlist),
            playlist_size: cranpose_core::mutableStateOf(playlist_size),
        }
    }
    fn save(&self) {
        let text = inline_windows::encode_positions(&[
            self.main.get_non_reactive(),
            self.equalizer.get_non_reactive(),
            self.playlist.get_non_reactive(),
        ]);
        let size = inline_windows::encode_size(self.playlist_size.get_non_reactive());
        for (key, text) in [(INLINE_LAYOUT_KEY, text), (INLINE_PLAYLIST_SIZE_KEY, size)] {
            if let Err(error) = cranpose_services::preferences().set(key, &text) {
                log::debug!("the window layout was not saved: {error:?}");
            }
        }
    }
    fn position(&self, pane: InlinePane) -> MutableState<Point> {
        match pane {
            InlinePane::Main => self.main,
            InlinePane::Equalizer => self.equalizer,
            InlinePane::Playlist => self.playlist,
        }
    }
    /// Each window on screen with the rectangle it covers.
    fn visible(&self, snapshot: &WinampState) -> Vec<(InlinePane, Rect)> {
        let scale = ui_scale();
        let rect = |pane: InlinePane, width: f32, height: f32| {
            let origin = self.position(pane).get_non_reactive();
            (
                pane,
                Rect {
                    x: origin.x,
                    y: origin.y,
                    width: scaled(width, scale),
                    height: scaled(height, scale),
                },
            )
        };
        let mut windows = Vec::new();
        if snapshot.main_visible {
            windows.push(rect(
                InlinePane::Main,
                MAIN_WIDTH,
                main_height(snapshot.main_shaded),
            ));
        }
        if snapshot.eq_visible {
            windows.push(rect(InlinePane::Equalizer, EQ_WIDTH, EQ_HEIGHT));
        }
        if snapshot.playlist_visible {
            let size = self.playlist_size.get_non_reactive();
            windows.push(rect(InlinePane::Playlist, size.width, size.height));
        }
        windows
    }
    /// Moves the windows hanging under the main window by as much as it
    /// grows or shrinks to `height`, and keeps the places.
    fn follow_main_height(&self, snapshot: &WinampState, height: f32) {
        let windows = self.visible(snapshot);
        let Some(main) = windows
            .iter()
            .position(|(pane, _)| *pane == InlinePane::Main)
        else {
            return;
        };
        let rects: Vec<Rect> = windows.iter().map(|(_, rect)| *rect).collect();
        let scale = ui_scale();
        let delta = scaled(height, scale) - rects[main].height;
        for index in inline_windows::hanging_below(main, &rects) {
            let (pane, rect) = windows[index];
            self.position(pane).set(Point::new(rect.x, rect.y + delta));
        }
        self.save();
    }
}
impl InlineDrag {
    fn position(&self) -> MutableState<Point> {
        self.windows.position(self.pane)
    }
    /// Takes the window at `pointer`: the main window takes every window
    /// attached to it, each at its offset from the main window.
    fn press(&self, pointer: Point) -> InlineDragSession {
        let origin = self.position().get_non_reactive();
        let windows = self.windows.visible(&self.player.get_non_reactive());
        let followers = match (
            self.pane,
            windows.iter().position(|(pane, _)| *pane == self.pane),
        ) {
            (InlinePane::Main, Some(lead)) => {
                let rects: Vec<Rect> = windows.iter().map(|(_, rect)| *rect).collect();
                inline_windows::attached_to(lead, &rects)
                    .into_iter()
                    .map(|index| {
                        let (pane, rect) = windows[index];
                        (pane, Point::new(rect.x - origin.x, rect.y - origin.y))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        InlineDragSession {
            grab: Point::new(pointer.x - origin.x, pointer.y - origin.y),
            followers,
        }
    }
    /// Moves the window under `pointer`, onto any edge it comes near, and the
    /// windows it carries with it.
    fn carry(&self, session: &InlineDragSession, pointer: Point) {
        let windows = self.windows.visible(&self.player.get_non_reactive());
        let Some((_, current)) = windows.iter().find(|(pane, _)| *pane == self.pane) else {
            return;
        };
        let proposed = Rect {
            x: pointer.x - session.grab.x,
            y: pointer.y - session.grab.y,
            ..*current
        };
        let others: Vec<Rect> = windows
            .iter()
            .filter(|(pane, _)| {
                *pane != self.pane && !session.followers.iter().any(|(held, _)| held == pane)
            })
            .map(|(_, rect)| *rect)
            .collect();
        let origin = inline_windows::snapped_origin(proposed, &others, inline_canvas_size());
        let origin = Point::new(snap_to_pixel(origin.x), snap_to_pixel(origin.y));
        self.position().set(origin);
        for (pane, offset) in &session.followers {
            self.windows
                .position(*pane)
                .set(Point::new(origin.x + offset.x, origin.y + offset.y));
        }
    }
}
/// Brings any window the page left outside its canvas back in, whenever the
/// canvas changes size or a window is shown.
#[composable]
fn InlineWindowsKeptInside(windows: WinampInlineWindowStates, player: MutableState<WinampState>) {
    let surface = cranpose_services::rememberHostSurfaceSize().get();
    let snapshot = player.get();
    cranpose_core::SideEffect(move || {
        let Some(canvas) = inline_canvas_size().filter(|_| surface.width > 0.0) else {
            return;
        };
        let visible = windows.visible(&snapshot);
        let rects: Vec<Rect> = visible.iter().map(|(_, rect)| *rect).collect();
        for ((pane, rect), origin) in visible
            .iter()
            .zip(inline_windows::kept_inside(&rects, canvas))
        {
            if origin != Point::new(rect.x, rect.y) {
                windows.position(*pane).set(origin);
            }
        }
    });
}
/// The canvas the windows share, where the platform reports one.
fn inline_canvas_size() -> Option<Size> {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    {
        web_current_surface_size()
    }
    #[cfg(not(all(feature = "web", target_arch = "wasm32")))]
    {
        None
    }
}
#[derive(Clone, Copy, Eq, PartialEq)]
struct WinampPeerWindowStates {
    main: WindowState,
    equalizer: WindowState,
    playlist: WindowState,
    scale: MutableState<f32>,
    stack: MutableState<Size>,
}
#[derive(Clone, Copy)]
struct WinampWindowPlacement {
    title: &'static str,
    initial_position: WinampInitialWindowPosition,
    state: WindowState,
}
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)]
enum WinampInitialWindowPosition {
    Host(Point),
    Screen(Point),
}
impl WinampPeerWindowStates {
    /// The window states at `scale`, with the saved layout applied before
    /// anything reads them.
    fn restored(scale: f32) -> Self {
        let windows = Self {
            main: WindowState::new(MAIN_WIDTH * scale, MAIN_HEIGHT * scale),
            equalizer: WindowState::new(EQ_WIDTH * scale, EQ_HEIGHT * scale),
            playlist: WindowState::new(PLAYLIST_WIDTH * scale, PLAYLIST_HEIGHT * scale),
            scale: cranpose_core::mutableStateOf(scale),
            stack: cranpose_core::mutableStateOf(Size::new(MAIN_WIDTH, PLAYLIST_HEIGHT)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(config) = load_saved_window_config() {
            apply_saved_window_config(windows, config);
        }
        windows
    }
}
#[composable]
fn rememberWinampTabState(navigation: Navigation) -> WinampTabState {
    cranpose_core::remember(|| {
        let peer_windows = WinampPeerWindowStates::restored(1.);
        WinampTabState {
            player: cranpose_core::mutableStateOf(WinampState {
                navigation,
                ..initial_winamp_state()
            }),
            detached: cranpose_core::mutableStateOf(native_winamp_windows_available()),
            inline_windows: WinampInlineWindowStates::saved_or_stacked(),
            peer_windows,
        }
    })
    .with(|state| *state)
}
#[composable]
pub(crate) fn WinampTab(tab_state: WinampTabState) {
    let scale = ui_scale();
    let state = tab_state.player;
    let native_available = native_winamp_windows_available();
    let detached = native_available && tab_state.detached.get();
    let snapshot = state.get();
    let skin_state = rememberWinampSkin(state);
    // Held across the inline/detached toggle on purpose: these used to live
    // inside the detached branch, so switching to inline and back forgot
    // which panes were docked and where the settings window was.
    let settings_window = rememberWindowState(SETTINGS_WIDTH, SETTINGS_HEIGHT);
    let dock = cranpose_core::rememberMutableStateOf(WinampDock::default);
    WinampRuntimeEffects(state, tab_state.peer_windows, skin_state);
    let skin = match skin_state.get() {
        Ok(skin) => skin,
        Err(error) => {
            WinampSkinError(error);
            return;
        }
    };
    Column(
        Modifier::empty()
            .fill_max_size()
            .background(Color(0.05, 0.06, 0.08, 1.0))
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::default(),
        move || {
            Text(
                format!(
                    "{} | pos {:>3.0}% vol {:>3.0}% bal {:>3.0}%",
                    snapshot.status,
                    snapshot.position * 100.0,
                    snapshot.volume * 100.0,
                    snapshot.balance * 100.0,
                ),
                Modifier::empty().padding(8.0),
                TextStyle::default(),
            );
            if native_available {
                DockToggleButton(tab_state.detached, detached);
            }
            if !detached {
                WinampInlineStage(
                    skin.clone(),
                    state,
                    skin_state,
                    tab_state.inline_windows,
                    scale,
                );
            } else {
                let inline = tab_state.inline_windows;
                WinampWindowStack(WinampWindowStackSpec {
                    skin: skin.clone(),
                    state,
                    skin_state,
                    peer_windows: tab_state.peer_windows,
                    settings_window,
                    places: WinampWindowPlaces {
                        main: WinampInitialWindowPosition::Host(inline.main.get()),
                        equalizer: WinampInitialWindowPosition::Host(inline.equalizer.get()),
                        playlist: WinampInitialWindowPosition::Host(inline.playlist.get()),
                        settings: WinampInitialWindowPosition::Host(inline.main.get()),
                    },
                    close: WinampCloseAction::SetStatus,
                    scale,
                    dock,
                    snapshot: snapshot.clone(),
                });
            }
        },
    );
}
/// The skin the player draws. A saved bundled or browser-stored skin is there
/// from the first frame; a saved skin file loads in the background.
#[composable]
fn rememberWinampSkin(state: MutableState<WinampState>) -> WinampSkinState {
    let skin_path = state.get_non_reactive().skin_path;
    let restored = skin_path.as_deref().and_then(restored_skin);
    let file_path = skin_path.filter(|_| restored.is_none());
    let skin_state = cranpose_core::rememberMutableStateOf(move || match restored {
        Some(skin) => Ok(skin),
        None => bundled_skin(),
    });
    cranpose_core::LaunchedEffect((), async move |_| {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = file_path {
            load_skin_file_background(
                state,
                skin_state,
                std::path::PathBuf::from(path),
                false,
                None,
                false,
            );
        }
        #[cfg(target_arch = "wasm32")]
        let _ = file_path;
    });
    skin_state
}
/// The saved skin that loads without waiting: a bundled one, or on the web one
/// kept in the browser's storage.
fn restored_skin(path: &str) -> Option<WinampSkin> {
    if let Some(entry) = bundled_skin_entry(path) {
        return load_skin(entry.bytes).ok();
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = browser_skins::load(cranpose_services::preferences().as_ref(), path).ok()?;
        return load_skin(&bytes).ok();
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}
#[cfg(not(target_arch = "wasm32"))]
fn load_skin_file_background(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    path: std::path::PathBuf,
    persist_path: bool,
    status_on_success: Option<String>,
    show_error_in_status: bool,
) {
    let path_for_work = path.clone();
    let saved_skin_path = persist_path.then(|| path.to_string_lossy().to_string());
    launch_blocking(
        move || load_skin_file(&path_for_work),
        move |result| match result.and_then(|loaded| loaded) {
            Ok(skin) => {
                skin_state.set(Ok(skin));
                if saved_skin_path.is_some() || status_on_success.is_some() {
                    state.update(|s| {
                        if let Some(path) = saved_skin_path {
                            s.skin_path = Some(path);
                        }
                        if let Some(status) = status_on_success {
                            s.status = status;
                        }
                    });
                }
            }
            Err(error) => {
                if show_error_in_status {
                    state.update(|s| s.status = format!("Skin Load Failed: {error}"));
                }
            }
        },
    );
}
struct BundledSkin {
    id: &'static str,
    label: &'static str,
    bytes: &'static [u8],
}
const BUNDLED_SKINS: &[BundledSkin] = &[
    BundledSkin {
        id: "silverplay",
        label: BUNDLED_SKIN_LABEL,
        bytes: include_bytes!("../../assets/skins/Catamp Silverplay.wsz"),
    },
    BundledSkin {
        id: "feral-night",
        label: "Catamp Feral Night (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Feral Night.wsz"),
    },
    BundledSkin {
        id: "cat-scan",
        label: "Catamp Cat Scan (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Cat Scan.wsz"),
    },
    BundledSkin {
        id: "seance",
        label: "Catamp Seance (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Seance.wsz"),
    },
    BundledSkin {
        id: "salvage",
        label: "Catamp Salvage (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Salvage.wsz"),
    },
    BundledSkin {
        id: "freefall",
        label: "Catamp Freefall (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Freefall.wsz"),
    },
    BundledSkin {
        id: "moonlit",
        label: "Catamp Catnip (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Catnip.wsz"),
    },
    BundledSkin {
        id: "moon-garden",
        label: "Catamp Moon Garden (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Moon Garden.wsz"),
    },
    BundledSkin {
        id: "midnight-snack",
        label: "Catamp Midnight Snack (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Midnight Snack.wsz"),
    },
    BundledSkin {
        id: "purr-chaos",
        label: "Catamp Purr Chaos (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Purr Chaos Font Fixed.wsz"),
    },
    BundledSkin {
        id: "aqua-mischief",
        label: "Catamp Aqua Mischief (Bundled)",
        bytes: include_bytes!("../../assets/skins/Catamp Aqua Mischief.wsz"),
    },
];
const BUNDLED_PREFIX: &str = "bundled:";
fn bundled_skin_entry(path: &str) -> Option<&'static BundledSkin> {
    let id = path.strip_prefix(BUNDLED_PREFIX)?;
    BUNDLED_SKINS.iter().find(|skin| skin.id == id)
}
fn studio_skin_path(path: Option<String>) -> Option<String> {
    path.filter(|path| bundled_skin_entry(path).is_none())
}
fn bundled_skin() -> Result<WinampSkin, String> {
    load_skin(BUNDLED_SKINS[0].bytes).map_err(|err| format!("{err:#}"))
}
#[cfg(not(target_arch = "wasm32"))]
fn load_skin_file(path: &std::path::Path) -> Result<WinampSkin, String> {
    let bytes = crate::content_io::read_document(path).map_err(|error| format!("{error}"))?;
    load_skin(&bytes).map_err(|err| format!("{err:#}"))
}
const BUNDLED_SKIN_LABEL: &str = "Catamp Silverplay (Bundled)";
#[derive(Clone, PartialEq)]
struct LibrarySkin {
    label: String,
    path: Option<std::path::PathBuf>,
}
#[cfg(not(target_arch = "wasm32"))]
fn skins_library_dir() -> std::path::PathBuf {
    app_config_dir().join("skins")
}
#[cfg(not(target_arch = "wasm32"))]
fn ensure_skins_library_dir() -> std::io::Result<std::path::PathBuf> {
    let dir = skins_library_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
fn bundled_library_skins() -> Vec<LibrarySkin> {
    BUNDLED_SKINS
        .iter()
        .enumerate()
        .map(|(i, skin)| LibrarySkin {
            label: skin.label.to_string(),
            path: (i > 0).then(|| std::path::PathBuf::from(format!("{BUNDLED_PREFIX}{}", skin.id))),
        })
        .collect()
}

fn list_library_skins() -> Vec<LibrarySkin> {
    let mut skins = bundled_library_skins();
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(entries) = std::fs::read_dir(skins_library_dir()) {
        let mut files: Vec<std::path::PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_file() && is_skin_archive(path))
            .collect();
        files.sort();
        for path in files {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("skin")
                .to_string();
            skins.push(LibrarySkin {
                label,
                path: Some(path),
            });
        }
    }
    #[cfg(target_arch = "wasm32")]
    skins.extend(
        browser_skins::list(cranpose_services::preferences().as_ref())
            .into_iter()
            .map(|(label, key)| LibrarySkin {
                label,
                path: Some(key.into()),
            }),
    );
    skins
}
#[cfg(not(target_arch = "wasm32"))]
fn is_skin_archive(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("wsz") | Some("zip")
    )
}
fn store_skin_in_library(bytes: &[u8], file_name: &str) -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        copy_into_library(bytes, file_name)
            .map(|path| path.to_string_lossy().to_string())
            .map_err(|error| error.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        browser_skins::save(cranpose_services::preferences().as_ref(), file_name, bytes)
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn copy_into_library(bytes: &[u8], file_name: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = ensure_skins_library_dir()?;
    let path = dir.join(sanitize_skin_file_name(file_name));
    std::fs::write(&path, bytes)?;
    Ok(path)
}
fn sanitize_skin_file_name(file_name: &str) -> String {
    let base = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .trim();
    let base = if base.is_empty() { "skin.wsz" } else { base };
    let cleaned: String = base
        .chars()
        .map(|ch| if ch.is_control() { '_' } else { ch })
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    if lower.ends_with(".wsz") || lower.ends_with(".zip") {
        cleaned
    } else {
        format!("{cleaned}.wsz")
    }
}
fn apply_library_skin(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    skin: &LibrarySkin,
) {
    match &skin.path {
        Some(path) => {
            if let Some(entry) = path.to_str().and_then(bundled_skin_entry) {
                match load_skin(entry.bytes) {
                    Ok(loaded) => {
                        skin_state.set(Ok(loaded));
                        let id = entry.id;
                        state.update(move |s| {
                            s.skin_path = Some(format!("{BUNDLED_PREFIX}{id}"));
                            s.status = "Loaded Bundled Skin".to_string();
                        });
                    }
                    Err(error) => {
                        state.update(|s| s.status = format!("Skin Load Failed: {error:#}"))
                    }
                }
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let label = skin.label.clone();
                load_skin_file_background(
                    state,
                    skin_state,
                    path.clone(),
                    true,
                    Some(format!("Loaded Skin {label}")),
                    true,
                );
            }
            #[cfg(target_arch = "wasm32")]
            {
                let key = path.to_string_lossy().to_string();
                match browser_skins::load(cranpose_services::preferences().as_ref(), &key) {
                    Ok(bytes) => {
                        apply_loaded_skin(state, skin_state, &bytes, &skin.label, Some(key))
                    }
                    Err(error) => state.update(|s| s.status = format!("Skin Load Failed: {error}")),
                }
            }
        }
        None => match bundled_skin() {
            Ok(loaded) => {
                skin_state.set(Ok(loaded));
                state.update(|s| {
                    s.skin_path = None;
                    s.status = "Loaded Bundled Skin".to_string();
                });
            }
            Err(error) => {
                state.update(|s| s.status = format!("Skin Load Failed: {error}"));
            }
        },
    }
}
#[composable]
fn WinampRuntimeEffects(
    state: MutableState<WinampState>,
    peer_windows: WinampPeerWindowStates,
    skin_state: WinampSkinState,
) {
    PlaybackProgressEffect(state);
    MediaCommandEffect(state);
    QueueBackgroundEffect(state);
    WinampKeyboard(state);
    DocumentPickerEffect(state);
    CranposePickerEffect(state);
    IncomingContentEffect(state);
    LibraryIndexEffect(state);
    media_metadata::MetadataEffect(state);
    LaunchArgPickEffect(state);
    SkinPickerEffect(state, skin_state);
    WebSurfaceSizeEffect(state);
    PlayerStatePersistence(state);
    NativeWindowPersistence(peer_windows);
    #[cfg(not(target_arch = "wasm32"))]
    SyncEffect(state);
}
#[composable]
fn LaunchArgPickEffect(state: MutableState<WinampState>) {
    cranpose_core::remember(move || {
        let args = cranpose::launch_args();
        match args.string("open-picker") {
            Some("folder") => request_pick(state, true, true),
            Some("files") => request_pick(state, false, true),
            _ => {}
        }
    });
}
#[composable]
fn DocumentPickerEffect(state: MutableState<WinampState>) {
    let import_playlist =
        cranpose_services::rememberOpenFileLauncher("cranamp.import-playlist", move |result| {
            receive_playlist_import(state, result)
        });
    let export_playlist =
        cranpose_services::rememberSaveDocumentLauncher("cranamp.export-playlist", move |result| {
            receive_playlist_export(state, result)
        });
    let pending = state.get().pending_document;
    cranpose_core::LaunchedEffect(pending.clone(), async move |_scope| match pending {
        None => {}
        Some(PendingDocument::ImportPlaylist) => {
            import_playlist.launch(playlist_picker_options());
        }
        Some(PendingDocument::ExportPlaylist(_)) => {
            let request = cranpose::SaveDocumentRequest::new("playlist.m3u", "audio/x-mpegurl");
            export_playlist.launch(request);
        }
    });
}
fn receive_playlist_import(
    state: MutableState<WinampState>,
    result: cranpose_services::LauncherResult<Option<cranpose::ContentHandle>>,
) {
    match result {
        Ok(Some(entry)) => {
            cranpose_core::spawn_ui_task(async move {
                match read_playlist(&entry).await {
                    Ok(tracks) => apply_playlist_tracks(state, tracks),
                    Err(error) => state.update(|app| {
                        app.pending_document = None;
                        app.status = error.to_string();
                    }),
                }
            });
        }
        Ok(None) => state.update(|app| {
            app.pending_document = None;
            app.status = "Import Cancelled".to_string();
        }),
        Err(error) => state.update(|app| {
            app.pending_document = None;
            app.status = error.to_string();
        }),
    }
}
fn receive_playlist_export(
    state: MutableState<WinampState>,
    result: cranpose_services::LauncherResult<Option<cranpose::ContentSinkRef>>,
) {
    match result {
        Ok(Some(sink)) => {
            let text = match state.get().pending_document {
                Some(PendingDocument::ExportPlaylist(text)) => text,
                _ => String::new(),
            };
            cranpose_core::spawn_ui_task(async move {
                match cranpose::write_all(&sink, text.into_bytes()).await {
                    Ok(()) => state.update(|app| {
                        app.pending_document = None;
                        app.status = "Exported Playlist".to_string();
                    }),
                    Err(error) => state.update(|app| {
                        app.pending_document = None;
                        app.status = error.to_string();
                    }),
                }
            });
        }
        Ok(None) => state.update(|app| {
            app.pending_document = None;
            app.status = "Export Cancelled".to_string();
        }),
        Err(error) => state.update(|app| {
            app.pending_document = None;
            app.status = error.to_string();
        }),
    }
}
#[composable]
fn LibraryIndexEffect(state: MutableState<WinampState>) {
    let scope = cranpose_core::rememberCoroutineScope();
    let playlist = state.get().playlist;
    cranpose_core::LaunchedEffect(
        (Rc::as_ptr(&playlist) as usize, playlist.len()),
        async move |_| {
            crate::library::enqueue_tracks(&playlist, scope.clone());
        },
    );
}
#[composable]
fn IncomingContentEffect(state: MutableState<WinampState>) {
    let incoming = cranpose_services::rememberIncomingContent();
    cranpose_core::CollectEvents(incoming, (), move |item| {
        let name = item.display_name();
        let Some(content) = item.content() else {
            log::warn!(target: "cranamp::incoming", "no readable content for {name:?}");
            state.update(|s| s.status = "Cannot Open Item".to_string());
            return;
        };
        cranpose_core::spawn_ui_task(async move {
            let tracks = match audio::tracks_from_picked_entry(content).await {
                Ok(tracks) => tracks,
                Err(error) => {
                    state.update(|s| s.status = error);
                    return;
                }
            };
            if tracks.is_empty() {
                log::info!(target: "cranamp::incoming", "{name:?} is not playable audio");
                state.update(|s| s.status = "No Supported Audio".to_string());
                return;
            }
            receive_incoming_tracks(state, tracks);
        });
    });
}
fn receive_incoming_tracks(state: MutableState<WinampState>, tracks: Vec<Track>) {
    let snapshot = state.get_non_reactive();
    let idle = snapshot.playback != PlaybackState::Playing;
    let first_new = snapshot.playlist.len();
    let added = tracks.len();
    state.update(|s| {
        append_playlist_tracks(s, tracks);
    });
    if idle {
        start_track(state, first_new);
    } else {
        state.update(move |s| s.status = format!("Added {added} Track(s)"));
    }
}
fn playlist_source_directory(source: &str) -> Option<std::path::PathBuf> {
    let decoded = cranpose_services::path_from_uri(source);
    let path = decoded
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new(source));
    if !path.is_absolute() {
        return None;
    }
    // Resolve references without probing the disk. A playlist may refer to a
    // network folder that is temporarily unavailable.
    path.parent().map(std::path::Path::to_path_buf)
}
fn playlist_picker_options() -> cranpose::FilePickerOptions {
    cranpose::FilePickerOptions::default()
        .with_title("Import playlist")
        .with_filter(cranpose::FileFilter::new(
            "Playlist",
            &["m3u", "m3u8", "pls"],
        ))
}
async fn read_playlist(entry: &cranpose::ContentHandle) -> Result<Vec<Track>, String> {
    let info = entry.metadata();
    let bytes = crate::content_io::read_content(entry, 1024 * 1024)
        .await
        .map_err(|error| error.to_string())?;
    let text =
        String::from_utf8(bytes).map_err(|error| format!("Playlist is not UTF-8: {error}"))?;
    let extension = info
        .name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let format = playlist_format_for_extension(&extension).unwrap_or(PlaylistFormat::M3u);
    let tracks = imported_tracks(&text, &info.identifier, format);
    if tracks.is_empty() {
        return Err("No playlist tracks".into());
    }
    Ok(tracks)
}
fn imported_tracks(text: &str, source: &str, format: PlaylistFormat) -> Vec<Track> {
    let base_directory = playlist_source_directory(source);
    parse_playlist(
        text,
        format,
        base_directory
            .as_deref()
            .map_or(PlaylistBase::None, PlaylistBase::Directory),
    )
}
fn apply_playlist_tracks(state: MutableState<WinampState>, tracks: Vec<Track>) {
    if tracks.is_empty() {
        state.update(|app| {
            app.pending_document = None;
            app.status = "No Playlist Tracks".to_string();
        });
        return;
    }
    let _ = audio::stop();
    state.update(|app| {
        app.pending_document = None;
        replace_playlist_tracks(app, tracks);
        app.playback = PlaybackState::Stopped;
        app.status = format!("Imported {} Track(s)", app.playlist.len());
    });
}
#[composable]
fn CranposePickerEffect(state: MutableState<WinampState>) {
    let folder_replace = cranpose_services::rememberOpenFolderLauncher(
        "cranamp.open-folder.replace",
        move |result| receive_folder(state, result, false),
    );
    let folder_append = cranpose_services::rememberOpenFolderLauncher(
        "cranamp.open-folder.append",
        move |result| receive_folder(state, result, true),
    );
    let files_replace =
        cranpose_services::rememberOpenFilesLauncher("cranamp.open-files.replace", move |result| {
            receive_files(state, result, false)
        });
    let files_append =
        cranpose_services::rememberOpenFilesLauncher("cranamp.open-files.append", move |result| {
            receive_files(state, result, true)
        });
    let snapshot = state.get();
    let pending = snapshot.pending_pick;
    cranpose_core::LaunchedEffect(
        (pending, snapshot.folder_scan_revision),
        async move |_scope| {
            let Some(request) = pending else {
                return;
            };
            let options = cranpose::FilePickerOptions::default().with_title(if request.folder {
                "Open folder"
            } else {
                "Open audio files"
            });
            match (request.folder, request.append) {
                (true, false) => folder_replace.launch(options),
                (true, true) => folder_append.launch(options),
                (false, false) => files_replace.launch(options),
                (false, true) => files_append.launch(options),
            }
        },
    );
}
fn receive_folder(
    state: MutableState<WinampState>,
    result: cranpose_services::LauncherResult<Option<cranpose::ContentFolderRef>>,
    append: bool,
) {
    match result {
        Ok(Some(folder)) => {
            state.update(|s| s.status = "Loading selection".to_string());
            cranpose_core::spawn_ui_task(async move {
                consume_folder_stream(state, cranpose::folder_files(folder), append).await;
            });
        }
        Ok(None) => state.update(|s| {
            s.pending_pick = None;
            s.status = "Open Cancelled".to_string();
        }),
        Err(error) => state.update(move |s| {
            s.pending_pick = None;
            s.status = error.to_string();
        }),
    }
}
fn receive_files(
    state: MutableState<WinampState>,
    result: cranpose_services::LauncherResult<Vec<cranpose::ContentHandle>>,
    append: bool,
) {
    match result {
        Ok(entries) if entries.is_empty() => state.update(|s| {
            s.pending_pick = None;
            s.status = "Open Cancelled".to_string();
        }),
        Ok(entries) => {
            state.update(|s| s.status = "Loading selection".to_string());
            cranpose_core::spawn_ui_task(async move {
                let mut tracks = Vec::new();
                let mut failure = None;
                for entry in entries {
                    match audio::tracks_from_picked_entry(entry.clone()).await {
                        Ok(added) => {
                            for track in &added {
                                crate::library::observe(entry.clone(), Some(track)).await;
                            }
                            tracks.extend(added);
                        }
                        Err(error) => failure = Some(error),
                    }
                }
                state.update(|s| s.pending_pick = None);
                load_recovered_tracks(state, tracks, append);
                if let Some(error) = failure {
                    state.update(|s| s.status = error);
                }
            });
        }
        Err(error) => state.update(move |s| {
            s.pending_pick = None;
            s.status = error.to_string();
        }),
    }
}
fn load_recovered_tracks(state: MutableState<WinampState>, tracks: Vec<Track>, append: bool) {
    if tracks.is_empty() {
        state.update(|s| s.status = "No audio files found".to_string());
    } else if append {
        append_playlist_and_play(state, tracks);
    } else {
        replace_playlist_and_play(state, tracks);
    }
}
async fn consume_folder_stream(
    state: MutableState<WinampState>,
    stream: cranpose::ContentStreamRef,
    append: bool,
) {
    let revision = state.get_non_reactive().folder_scan_revision;
    crate::library::begin_scan();
    state.update(|s| s.status = "Scanning folder".to_string());
    log::info!(target: "cranamp::picker", "folder stream started (append={append})");
    const BATCH: usize = 24;
    let replace = !append;
    let mut started = false;
    let mut total = 0usize;
    let mut seen = 0usize;
    let mut failure = None;
    let mut batch: Vec<Track> = Vec::with_capacity(BATCH);
    let flush = |batch: &mut Vec<Track>, total: &mut usize, started: &mut bool| {
        if batch.is_empty() {
            return;
        }
        batch.sort_by(|a, b| a.display_title().cmp(b.display_title()));
        *total += batch.len();
        let ready = std::mem::take(batch);
        let first_added = state.get_non_reactive().playlist.len();
        let autoplay =
            !*started && (replace || state.get_non_reactive().playback == PlaybackState::Stopped);
        state.update(|s| {
            if replace && !*started {
                replace_playlist_tracks(s, ready);
            } else {
                append_playlist_tracks(s, ready);
            }
            if autoplay {
                s.folder_autoplay = Some(FolderAutoplay::Waiting(if replace {
                    0
                } else {
                    first_added
                }));
            }
        });
        resume_folder_autoplay(state);
        *started = true;
    };
    loop {
        let next = stream.next().await;
        if state.get_non_reactive().folder_scan_revision != revision {
            return;
        }
        match next {
            Ok(Some(entry)) => {
                seen += 1;
                let name = entry.metadata().name;
                match audio::track_from_picked_file(entry.clone()).await {
                    Ok(Some(track)) => {
                        crate::library::observe(entry, Some(&track)).await;
                        batch.push(track);
                    }
                    Ok(None) => {
                        crate::library::observe(entry, None).await;
                        log::info!(target: "cranamp::picker", "skipped non-audio entry: {name:?}")
                    }
                    Err(error) => failure = Some(error),
                }
                if state.get_non_reactive().folder_scan_revision != revision {
                    return;
                }
                if !started
                    || matches!(
                        state.get_non_reactive().folder_autoplay,
                        Some(FolderAutoplay::Waiting(_))
                    )
                    || batch.len() >= BATCH
                {
                    flush(&mut batch, &mut total, &mut started);
                    state.update(|s| s.status = format!("Scanning {total} tracks…"));
                    coroflow::yield_now().await;
                }
            }
            Ok(None) => {
                flush(&mut batch, &mut total, &mut started);
                log::info!(
                    target: "cranamp::picker",
                    "folder stream finished: {total} audio of {seen} files discovered"
                );
                state.update(|s| {
                    s.pending_pick = None;
                    s.status = if let Some(error) = failure {
                        format!("Loaded {total} tracks; {error}")
                    } else if total == 0 {
                        "No audio files found".to_string()
                    } else {
                        format!("Loaded {total} Track(s)")
                    };
                });
                break;
            }
            Err(error) => {
                log::warn!(target: "cranamp::picker", "folder stream error: {error}");
                flush(&mut batch, &mut total, &mut started);
                state.update(move |s| {
                    s.pending_pick = None;
                    s.status = format!("Scan error: {error}");
                });
                break;
            }
        }
    }
}
#[composable]
fn SkinPickerEffect(state: MutableState<WinampState>, skin_state: WinampSkinState) {
    let skin_picker =
        cranpose_services::rememberOpenFileLauncher("cranamp.open-skin", move |result| {
            receive_skin_pick(state, skin_state, result)
        });
    let pending = state.get().pending_skin_pick;
    cranpose_core::LaunchedEffect(pending, async move |_scope| {
        if !pending {
            return;
        }
        let options = cranpose::FilePickerOptions::default()
            .with_title("Open WSZ skin")
            .with_filter(cranpose::FileFilter::new("WSZ skin", &["wsz", "zip"]));
        skin_picker.launch(options);
    });
}
fn receive_skin_pick(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    result: cranpose_services::LauncherResult<Option<cranpose::ContentHandle>>,
) {
    match result {
        Ok(Some(entry)) => {
            let label = entry.metadata().name;
            cranpose_core::spawn_ui_task(async move {
                match crate::content_io::read_content(&entry, crate::content_io::MAX_DOCUMENT_BYTES)
                    .await
                {
                    Ok(bytes) => {
                        state.update(|s| s.pending_skin_pick = false);
                        if let Err(error) = load_skin(&bytes) {
                            state.update(|s| s.status = format!("Skin Load Failed: {error:#}"));
                            return;
                        }
                        match store_skin_in_library(&bytes, &label) {
                            Ok(path) => {
                                apply_loaded_skin(state, skin_state, &bytes, &label, Some(path))
                            }
                            Err(error) => {
                                apply_loaded_skin(
                                    state,
                                    skin_state,
                                    &bytes,
                                    &label,
                                    Some("session:skin".into()),
                                );
                                state.update(|s| s.status = format!(
                                    "Skin loaded for this session only; could not save to library: {error}"
                                ));
                            }
                        }
                    }
                    Err(error) => state.update(|s| {
                        s.pending_skin_pick = false;
                        s.status = format!("Skin Load Failed: {error}");
                    }),
                }
            });
        }
        Ok(None) => state.update(|s| {
            s.pending_skin_pick = false;
            s.status = "Skin Open Cancelled".to_string();
        }),
        Err(error) => state.update(|s| {
            s.pending_skin_pick = false;
            s.status = error.to_string();
        }),
    }
}
#[composable]
fn WebSurfaceSizeEffect(_state: MutableState<WinampState>) {}
#[composable]
fn PlaybackProgressEffect(state: MutableState<WinampState>) {
    let progress = cranpose_services::rememberPlaybackProgress();
    let media_state = cranpose_services::rememberPlaybackState();
    let position = progress.get();
    let media = media_state.get();
    let ended = matches!(media, cranpose_services::PlaybackState::Ended);
    let failure = match &media {
        cranpose_services::PlaybackState::Failed(error) => Some(error.to_string()),
        _ => None,
    };
    let failure_key = failure.clone();
    cranpose_core::LaunchedEffect(
        (position, ended, failure_key),
        async move |_scope| match failure.as_deref() {
            Some(error) => sync_playback_failure(state, error),
            None => sync_playback_progress(state, &position, ended),
        },
    );
}
// Follows the buttons pressed outside the app: the lock screen, the notification, a headset,
// and the pause that Android asks for when headphones go away. Cranpose has already played,
// paused or stopped the media by then. Next and Previous need the playlist, which only the app
// has.
#[composable]
fn MediaCommandEffect(state: MutableState<WinampState>) {
    cranpose_core::CollectEvents(
        cranpose_services::rememberMediaCommands(),
        (),
        move |command| {
            let media_playing = cranpose_services::playback_state().is_playing();
            let mut direction = None;
            state.update(|s| direction = follow_media_command(s, command, media_playing));
            match direction {
                Some(TrackDirection::Next) => next_track(state),
                Some(TrackDirection::Previous) => previous_track(state),
                None => {}
            }
        },
    );
}
// Cranpose gives up its own background work when a track ends. Android and iOS then stop
// running the app off screen. The next track starts from this effect's state, so the app holds
// its own background work while its queue plays. Each track takes a new lease. iOS then begins
// a new background task, which keeps the app running while the next track opens.
#[composable]
fn QueueBackgroundEffect(state: MutableState<WinampState>) {
    let key = queue_background_key(&state.get());
    cranpose_core::DisposableEffect(key, move |scope| {
        let lease = key.map(|_| cranpose_services::acquire_background_work("Playing"));
        scope.on_dispose(move || drop(lease))
    });
}
// The track that the queue plays or opens, while the player is meant to play.
fn queue_background_key(s: &WinampState) -> Option<usize> {
    (s.playback == PlaybackState::Playing).then(|| s.current_index.unwrap_or(0))
}

// Brings the player state in line with a command that Cranpose has carried out. Returns the
// track to move to for Next and Previous.
fn follow_media_command(
    s: &mut WinampState,
    command: cranpose_services::MediaCommand,
    media_playing: bool,
) -> Option<TrackDirection> {
    use cranpose_services::MediaCommand;
    match command {
        MediaCommand::Play | MediaCommand::Pause | MediaCommand::TogglePlayPause => {
            let playback = if media_playing {
                PlaybackState::Playing
            } else if s.playback == PlaybackState::Playing {
                PlaybackState::Paused
            } else {
                s.playback
            };
            if playback != s.playback {
                s.playback = playback;
                let label = if media_playing { "Playing" } else { "Paused" };
                s.status = current_track_status(s, label);
            }
            None
        }
        MediaCommand::Stop => {
            s.playback = PlaybackState::Stopped;
            s.position = 0.0;
            s.elapsed_seconds = 0.0;
            s.title_marquee_phase = 0.0;
            s.status = "Stopped".to_string();
            None
        }
        MediaCommand::Next => Some(TrackDirection::Next),
        MediaCommand::Previous => Some(TrackDirection::Previous),
        MediaCommand::SeekTo(_) => None,
    }
}
#[composable]
fn PlayerStatePersistence(state: MutableState<WinampState>) {
    let last_saved = cranpose_core::remember(|| None::<SavedPlayerState>);
    let last_key = cranpose_core::remember(|| None::<SavedPlayerStateKey>);
    let snapshot = state.get();
    let key = SavedPlayerStateKey::from_state(&snapshot);
    let config = if last_key.with(|last| last.as_ref() == Some(&key)) {
        None
    } else {
        let config = SavedPlayerState::from_state(&snapshot);
        Some((key, config))
    };
    #[cfg(not(target_arch = "wasm32"))]
    let sync_tracks = config.as_ref().map(|_| sync_tracks_from_state(&snapshot));
    cranpose_core::SideEffect(move || {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tracks) = sync_tracks {
            crate::sync::runtime::set_playlist(tracks);
        }
        let Some((key, config)) = config else { return };
        last_saved.update(|last| {
            if last.as_ref() != Some(&config) {
                save_player_state_background(config.clone());
                *last = Some(config);
            }
            last_key.replace(Some(key));
        });
    });
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_tracks_from_state(state: &WinampState) -> Vec<crate::sync::SyncTrack> {
    state
        .playlist
        .iter()
        .filter_map(|track| {
            let path = track.path.clone().filter(|path| !path.is_empty())?;
            Some(crate::sync::SyncTrack {
                title: track.title.clone(),
                path,
                duration_s: track.duration_seconds,
            })
        })
        .collect()
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_record_resume(state: &WinampState) {
    let Some(track) = state
        .current_index
        .and_then(|index| state.playlist.get(index))
    else {
        return;
    };
    let Some(path) = track.path.as_deref().filter(|path| !path.is_empty()) else {
        return;
    };
    crate::sync::runtime::record_resume(
        path,
        &track.title,
        track.duration_seconds,
        state.elapsed_seconds,
    );
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_record_play(state: &WinampState) {
    let Some(track) = state
        .current_index
        .and_then(|index| state.playlist.get(index))
    else {
        return;
    };
    let Some(path) = track.path.as_deref().filter(|path| !path.is_empty()) else {
        return;
    };
    crate::sync::runtime::record_play(path, &track.title, track.duration_seconds);
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_apply_pending_resume(state: MutableState<WinampState>, snap: &WinampState) {
    let Some((index, seconds)) = snap.pending_resume else {
        return;
    };
    if snap.current_index != Some(index) || snap.playback != PlaybackState::Playing {
        return;
    }
    let Some(duration) = snap.duration_seconds.filter(|duration| *duration > 0.0) else {
        return;
    };
    if snap.elapsed_seconds + 1.0 >= seconds {
        state.update(|s| s.pending_resume = None);
        return;
    }
    let fraction = (seconds / duration).clamp(0.0, 1.0);
    let _ = audio::seek_fraction(fraction);
    state.update(|s| {
        s.pending_resume = None;
        s.elapsed_seconds = seconds.min(duration);
        s.position = fraction;
    });
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_try_apply_resume(state: MutableState<WinampState>, merged: &crate::sync::MergedSync) {
    let Some(resume) = merged.resume.as_ref() else {
        return;
    };
    if resume.position_s < 5.0 {
        return;
    }
    let snapshot = state.get_non_reactive();
    let matched = snapshot.playlist.iter().position(|track| {
        crate::sync::TrackFingerprint::from_path(
            track.path.as_deref().unwrap_or_default(),
            track.duration_seconds,
        )
        .matches(&resume.fingerprint)
    });
    let Some(index) = matched else {
        return;
    };
    let seconds = resume.position_s;
    let stamp = format!("{}:{:02}", (seconds as u32) / 60, (seconds as u32) % 60);
    state.update(|s| {
        s.current_index = Some(index);
        set_playlist_selection(s, [index]);
        scroll_playlist_to_track(s, index);
        s.pending_resume = Some((index, seconds));
        s.status = format!("Resume available at {stamp}");
    });
}
#[cfg(not(target_arch = "wasm32"))]
#[composable]
fn SyncEffect(state: MutableState<WinampState>) {
    cranpose_core::remember(crate::sync::runtime::start_worker);
    cranpose_coroflow::CollectFlow((), crate::sync::runtime::first_merged(), move |merged| {
        sync_try_apply_resume(state, &merged);
    });
    let folder =
        cranpose_services::rememberWritableFolderLauncher("cranamp.sync-folder", move |result| {
            receive_sync_folder(state, result)
        });
    let pending_folder_pick = state.get().pending_sync_folder_pick;
    cranpose_core::LaunchedEffect(pending_folder_pick, async move |_scope| {
        if pending_folder_pick {
            folder.launch(cranpose::FilePickerOptions::default().with_title("Choose sync folder"));
        }
    });
}
#[cfg(not(target_arch = "wasm32"))]
fn receive_sync_folder(
    state: MutableState<WinampState>,
    result: cranpose_services::LauncherResult<Option<String>>,
) {
    let status = match result {
        Ok(Some(handle)) => {
            launch_blocking(
                move || {
                    let _ = crate::sync::runtime::set_folder(Some(handle));
                },
                |_| {},
            );
            "Sync folder set".to_string()
        }
        Ok(None) => "Sync folder unchanged".to_string(),
        Err(error) => error.to_string(),
    };
    state.update(move |s| {
        s.pending_sync_folder_pick = false;
        s.status = status.clone();
    });
}
fn sync_playback_failure(state: MutableState<WinampState>, error: &str) {
    let snapshot = state.get_non_reactive();
    if matches!(snapshot.folder_autoplay, Some(FolderAutoplay::Opening(_))) {
        return;
    }
    if let Some(index) = snapshot.current_index {
        if let Some(track) = snapshot.playlist.get(index) {
            finish_track_start(state, index, track, Err(error.to_string()));
            return;
        }
    }
    state.update(|s| apply_playback_failure_in_state(s, error));
}
fn apply_playback_failure_in_state(state: &mut WinampState, error: &str) {
    state.playback = PlaybackState::Stopped;
    state.elapsed_seconds = 0.0;
    state.position = 0.0;
    let title = state
        .current_index
        .and_then(|index| state.playlist.get(index))
        .map(|track| track.title.clone());
    state.status = match title {
        Some(title) => format!("Cannot Play {title}: {error}"),
        None => format!("Cannot Play: {error}"),
    };
}
fn sync_playback_progress(
    state: MutableState<WinampState>,
    progress: &cranpose_services::PlaybackProgress,
    finished: bool,
) {
    let snapshot = state.get_non_reactive();
    if snapshot.playback != PlaybackState::Playing || playlist_scroll_drag_active() {
        return;
    }
    {
        {
            let elapsed_seconds = progress.position.as_secs_f32();
            let reported_duration = progress.duration.map(|duration| duration.as_secs_f32());
            state.update(|s| {
                let duration = reported_duration.or(s.duration_seconds);
                let elapsed = normalized_elapsed_seconds(elapsed_seconds, duration);
                s.elapsed_seconds = elapsed;
                if elapsed > 0.0 {
                    s.folder_autoplay = None;
                }
                s.duration_seconds = duration;
                if let (Some(index), Some(duration)) = (s.current_index, duration) {
                    if let Some(track) = s
                        .playlist
                        .get(index)
                        .filter(|track| track.duration_seconds.is_none())
                    {
                        let mut track = track.clone();
                        track.duration_seconds = Some(duration);
                        playlist_tracks_mut(s)[index] = track;
                    }
                }
                s.position = progress_fraction(elapsed, duration);
                s.title_marquee_phase = elapsed * TITLE_MARQUEE_CHARS_PER_SECOND;
            });
            #[cfg(not(target_arch = "wasm32"))]
            {
                let snapshot = state.get_non_reactive();
                sync_record_resume(&snapshot);
                sync_apply_pending_resume(state, &snapshot);
            }
            if finished {
                advance_finished_track(state);
            }
        }
    }
}
fn normalized_elapsed_seconds(elapsed: f32, duration: Option<f32>) -> f32 {
    let elapsed = elapsed.max(0.0);
    let Some(duration) = duration.filter(|duration| *duration > 0.0) else {
        return elapsed;
    };
    elapsed.min(duration)
}
fn progress_fraction(elapsed: f32, duration: Option<f32>) -> f32 {
    duration
        .filter(|duration| *duration > 0.0)
        .map(|duration| (elapsed / duration).clamp(0.0, 1.0))
        .unwrap_or(0.0)
}
#[composable]
pub fn WinampWidgetApp() {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    {
        WinampSurfaceApp();
    }
    #[cfg(not(all(feature = "web", target_arch = "wasm32")))]
    {
        WinampSurfaceApp();
    }
}
#[composable]
fn WinampStudioSurface(state: MutableState<WinampState>, skin_state: WinampSkinState) {
    WinampStudioSurfaceWithInset(state, skin_state, 0.0);
}

#[composable]
fn WinampStudioSurfaceWithInset(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    bottom_inset: f32,
) {
    let sessions = cranpose_core::remember(|| {
        std::collections::BTreeMap::<Option<String>, studio::SharedDocument>::new()
    });
    let snapshot = state.get();
    let key = studio_skin_path(snapshot.skin_path.clone());
    let cached = sessions.with(|all| all.get(&key).cloned());
    if cached.is_none() && !snapshot.studio_open {
        return;
    }
    let opened = cached
        .map(Ok)
        .unwrap_or_else(|| studio::new_mobile_document(key.as_deref()));
    match opened {
        Ok(document) => {
            sessions.update(|all| {
                all.insert(key, document.clone());
            });
            let applied_document = document.clone();
            studio::AdaptiveSkinStudio(
                document,
                studio::StudioHost {
                    close: Rc::new(move || {
                        state.update(|s| s.studio_open = false);
                    }),
                    apply: Rc::new(
                        move |bytes: Vec<u8>, path: String| match load_skin(&bytes) {
                            Ok(skin) => {
                                sessions.update(|all| {
                                    all.insert(Some(path.clone()), applied_document.clone());
                                });
                                skin_state.set(Ok(skin));
                                state.update(|s| {
                                    s.skin_path = Some(path);
                                    s.status = "Applied Studio skin".into();
                                });
                            }
                            Err(error) => state.update(|s| s.status = error.to_string()),
                        },
                    ),
                },
                snapshot.studio_open,
                bottom_inset,
            );
        }
        Err(error) => {
            let message = error.to_string();
            cranpose_core::SideEffect(move || {
                state.update(|s| {
                    s.studio_open = false;
                    s.status = format!("Skin Studio: {message}");
                    s.settings_open = true;
                })
            });
        }
    }
}
#[composable]
pub fn WinampStackedApp() {
    let tab_state = rememberWinampTabState(Navigation::External);
    let skin_state = rememberWinampSkin(tab_state.player);
    WinampRuntimeEffects(tab_state.player, tab_state.peer_windows, skin_state);
    #[cfg(target_os = "android")]
    AndroidPlayerWindow(tab_state.player);
    {
        WinampStudioSurface(tab_state.player, skin_state);
        if tab_state.player.get().studio_open {
            return;
        }
    }
    let skin = match skin_state.get() {
        Ok(skin) => skin,
        Err(error) => {
            WinampSkinError(error);
            return;
        }
    };
    Box(
        Modifier::empty()
            .fill_max_size()
            .clip_to_bounds()
            .background(Color(0.02, 0.02, 0.03, 1.0)),
        BoxSpec::default(),
        move || WinampStackedFill(skin.clone(), tab_state.player, skin_state),
    );
}
/// The player's windows stacked into one column that fills the surface it is
/// given, with the settings sheet over them.
#[composable]
fn WinampStackedFill(
    skin: WinampSkin,
    player: MutableState<WinampState>,
    skin_state: WinampSkinState,
) {
    let display_color = skin.display_text_color;
    BoxWithConstraints(Modifier::empty().fill_max_size(), move |scope| {
        let snapshot = player.get();
        let layout = stacked_layout(
            scope.max_width().0,
            scope.max_height().0,
            &snapshot,
            ui_scale(),
        );
        let drag = rememberStackedDrag(layout, snapshot);
        WinampStackedStage(skin.clone(), player, skin_state, layout, drag);
        SettingsModal(player, skin_state, display_color, ui_scale());
    });
}
#[cfg(target_os = "android")]
fn stacked_layout(
    available_width: f32,
    available_height: f32,
    snapshot: &WinampState,
    fallback_scale: f32,
) -> StackedLayout {
    if android_floating_overlay_enabled() {
        resizable_stacked_layout(
            available_width,
            available_height,
            0.0,
            0.0,
            snapshot,
            fallback_scale,
        )
    } else {
        fullscreen_stacked_layout(available_width, available_height, snapshot, fallback_scale)
    }
}
#[cfg(all(feature = "web", target_arch = "wasm32"))]
fn stacked_layout(
    _available_width: f32,
    _available_height: f32,
    snapshot: &WinampState,
    _fallback_scale: f32,
) -> StackedLayout {
    web_stacked_layout(snapshot)
}
#[cfg(not(any(target_os = "android", all(feature = "web", target_arch = "wasm32"))))]
fn stacked_layout(
    available_width: f32,
    available_height: f32,
    snapshot: &WinampState,
    fallback_scale: f32,
) -> StackedLayout {
    fullscreen_stacked_layout(available_width, available_height, snapshot, fallback_scale)
}
#[derive(Clone, Copy, PartialEq)]
enum StackedDrag {
    Fixed,
    #[cfg(target_os = "android")]
    Host {
        host_window: AndroidHostWindowState,
        overlay_position: MutableState<Point>,
    },
}
impl StackedDrag {
    fn target(self, position: Point) -> WinampDragTarget {
        match self {
            Self::Fixed => WinampDragTarget::Fixed(position),
            #[cfg(target_os = "android")]
            Self::Host {
                host_window,
                overlay_position,
            } => WinampDragTarget::AndroidHost {
                position,
                host_window,
                overlay_position,
            },
        }
    }
}
#[cfg(target_os = "android")]
#[composable]
fn AndroidPlayerWindow(player: MutableState<WinampState>) {
    let snapshot = player.get();
    if snapshot.studio_open || android_floating_overlay_enabled() {
        return;
    }
    let available = cranpose_services::host_surface_size();
    let initial =
        fullscreen_stacked_layout(available.width, available.height, &snapshot, ui_scale());
    let window = rememberAndroidHostWindowState(
        stacked_surface_width(initial),
        stacked_surface_height(&snapshot, initial),
    );
    let actual = window.actual_size();
    if actual.width > 0. && actual.height > 0. {
        let layout = fullscreen_stacked_layout(actual.width, actual.height, &snapshot, ui_scale());
        let wanted = Size::new(
            stacked_surface_width(layout),
            stacked_surface_height(&snapshot, layout),
        );
        cranpose_core::SideEffect(move || {
            if window.requested_size_non_reactive() != wanted {
                let _ = window.set_size(wanted);
            }
        });
    }
}

#[cfg(target_os = "android")]
#[composable]
fn rememberStackedDrag(layout: StackedLayout, snapshot: WinampState) -> StackedDrag {
    let overlay_enabled = android_floating_overlay_enabled();
    if !overlay_enabled {
        return StackedDrag::Fixed;
    }

    let overlay_position = cranpose_core::rememberMutableStateOf(|| {
        Point::new(
            ANDROID_OVERLAY_INITIAL_X as f32,
            ANDROID_OVERLAY_INITIAL_Y as f32,
        )
    });
    let host_window_size = Size::new(
        stacked_surface_width(layout),
        stacked_surface_height(&snapshot, layout),
    );
    let host_window =
        rememberAndroidHostWindowState(host_window_size.width, host_window_size.height);
    let surface_origin = if overlay_enabled {
        let position = overlay_position.get();
        Point::new(
            position.x + layout.content_left_inset,
            position.y + layout.content_top_inset,
        )
    } else {
        Point::new(layout.content_left_inset, layout.content_top_inset)
    };
    cranpose_core::SideEffect(move || {
        set_android_winamp_surface_origin(surface_origin);
        if host_window.requested_size_non_reactive() != host_window_size {
            let _ = host_window.set_size(host_window_size);
        }
    });
    if overlay_enabled {
        StackedDrag::Host {
            host_window,
            overlay_position,
        }
    } else {
        StackedDrag::Fixed
    }
}
#[cfg(not(target_os = "android"))]
#[composable]
fn rememberStackedDrag(_layout: StackedLayout, _snapshot: WinampState) -> StackedDrag {
    StackedDrag::Fixed
}
#[composable]
pub fn WinampSurfaceApp() {
    let tab_state = rememberWinampTabState(Navigation::External);
    let skin_state = rememberWinampSkin(tab_state.player);
    WinampRuntimeEffects(tab_state.player, tab_state.peer_windows, skin_state);
    let floating = rememberFloatingSurface();
    FloatingSurfaceSize(floating, tab_state.player);
    {
        WinampStudioSurface(tab_state.player, skin_state);
        if tab_state.player.get().studio_open {
            return;
        }
    }
    let skin = match skin_state.get() {
        Ok(skin) => skin,
        Err(error) => {
            WinampSkinError(error);
            return;
        }
    };
    Box(
        Modifier::empty()
            .fill_max_size()
            .clip_to_bounds()
            .background(Color(0.02, 0.02, 0.03, 1.0)),
        BoxSpec::default(),
        move || {
            if floating {
                WinampStackedFill(skin.clone(), tab_state.player, skin_state);
            } else {
                WinampInlineStage(
                    skin.clone(),
                    tab_state.player,
                    skin_state,
                    tab_state.inline_windows,
                    ui_scale(),
                );
            }
        },
    );
}
/// The size a floating player window takes while Skin Studio is open in it.
const FLOATING_STUDIO_SIZE: Size = Size {
    width: 1100.0,
    height: 760.0,
};
/// The size a floating player window asks for: the stacked player exactly,
/// or room for Skin Studio while it is open. Nothing while the player is
/// part of a page.
fn floating_surface_size(floating: bool, snapshot: &WinampState) -> Option<Size> {
    if !floating {
        None
    } else if snapshot.studio_open {
        Some(FLOATING_STUDIO_SIZE)
    } else {
        Some(Size::new(
            MAIN_WIDTH,
            main_height(snapshot.main_shaded)
                + if snapshot.eq_visible { EQ_HEIGHT } else { 0.0 }
                + if snapshot.playlist_visible {
                    PLAYLIST_HEIGHT
                } else {
                    0.0
                },
        ))
    }
}
/// Asks the host for [`floating_surface_size`] whenever it changes.
#[composable]
fn FloatingSurfaceSize(floating: bool, player: MutableState<WinampState>) {
    let snapshot = player.get();
    let wanted = floating_surface_size(floating, &snapshot);
    let open_size = floating_surface_size(true, &snapshot);
    let asked = cranpose_core::remember(|| Rc::new(Cell::new(None::<Size>))).with(Rc::clone);
    cranpose_core::SideEffect(move || {
        if let Some(size) = open_size {
            FLOATING_OPEN_SIZE.with(|cell| cell.set(size));
        }
        if asked.get() == wanted {
            return;
        }
        asked.set(wanted);
        if let Some(size) = wanted {
            if let Err(error) =
                cranpose_services::request_host_surface_size(size.width, size.height)
            {
                log::debug!("the floating player kept its size: {error:?}");
            }
        }
    });
}
thread_local! {
    static FLOATING_SURFACE: Cell<bool> = const { Cell::new(false) };
    static FLOATING_SURFACE_STATE: Cell<Option<MutableState<bool>>> = const { Cell::new(None) };
    static FLOATING_OPEN_SIZE: Cell<Size> = const {
        Cell::new(Size {
            width: MAIN_WIDTH,
            height: MAIN_HEIGHT + EQ_HEIGHT + PLAYLIST_HEIGHT,
        })
    };
}
/// The size a floating window has to open at to hold the player as it is now,
/// so the window is exact from the first frame.
pub fn floating_open_size() -> Size {
    FLOATING_OPEN_SIZE.with(Cell::get)
}
/// Tells the player whether its surface is a floating window of its own, such
/// as a browser's picture-in-picture window, rather than part of a page.
pub fn set_floating_surface(floating: bool) {
    FLOATING_SURFACE.with(|cell| cell.set(floating));
    if let Some(state) = FLOATING_SURFACE_STATE.with(Cell::get) {
        state.set(floating);
    }
}
#[composable]
fn rememberFloatingSurface() -> bool {
    let state = cranpose_core::rememberMutableStateOf(|| FLOATING_SURFACE.with(Cell::get));
    cranpose_core::DisposableEffect((), move |scope| {
        FLOATING_SURFACE_STATE.with(|cell| cell.set(Some(state)));
        // A change that arrived before the effect ran is not lost.
        state.set(FLOATING_SURFACE.with(Cell::get));
        scope.on_dispose(|| FLOATING_SURFACE_STATE.with(|cell| cell.set(None)))
    });
    state.get()
}
#[composable]
fn WinampSkinError(error: String) {
    Column(
        Modifier::empty().padding(16.0),
        ColumnSpec::default(),
        move || {
            Text(
                "Failed to load WSZ skin",
                Modifier::empty(),
                TextStyle::default(),
            );
            Text(error.clone(), Modifier::empty(), TextStyle::default());
        },
    );
}
#[composable]
fn DockToggleButton(detached_state: MutableState<bool>, detached: bool) {
    Button(
        Modifier::empty()
            .background(Color(0.18, 0.34, 0.58, 1.0))
            .rounded_corners(8.0)
            .padding(16.0),
        ButtonSpec::default(),
        move || {
            detached_state.set(!detached_state.get_non_reactive());
        },
        move || {
            Text(
                if detached { "Dock" } else { "Undock" },
                Modifier::empty(),
                TextStyle::default(),
            );
        },
    );
}
#[composable]
fn WinampInlineStage(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    windows: WinampInlineWindowStates,
    scale: f32,
) {
    Box(
        Modifier::empty()
            .fill_max_size()
            .clip_to_bounds()
            .background(Color(0.02, 0.02, 0.03, 1.0))
            .rounded_corners(8.0),
        BoxSpec::default(),
        move || {
            InlineWindowsKeptInside(windows, state);
            PopupMenuDismissLayer(state);
            let drag = |pane| {
                WinampDragTarget::Inline(InlineDrag {
                    pane,
                    windows,
                    player: state,
                })
            };
            // Closed with Alt+W, the main window leaves the others where
            // they are, as Winamp's did.
            if state.get().main_visible {
                MainWindow(
                    skin.clone(),
                    state,
                    skin_state,
                    drag(InlinePane::Main),
                    WinampCloseAction::SetStatus,
                    scale,
                );
            }
            if state.get().eq_visible {
                EqualizerWindow(skin.clone(), state, drag(InlinePane::Equalizer), scale);
            }
            if state.get().playlist_visible {
                PlaylistWindow(
                    PlaylistSkin::of(&skin),
                    state,
                    drag(InlinePane::Playlist),
                    {
                        let size = windows.playlist_size.get();
                        WinampWindowSize::Fixed(Size::new(
                            scaled(size.width, scale),
                            scaled(size.height, scale),
                        ))
                    },
                    scale,
                );
            }
            SettingsModal(state, skin_state, skin.display_text_color, scale);
        },
    );
}
#[composable]
fn WinampStackedStage(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    layout: StackedLayout,
    drag: StackedDrag,
) {
    let snapshot = state.get();
    let scale = layout.scale;
    let mut y = 0.0;
    let main_y = y;
    y += main_height(snapshot.main_shaded);
    let equalizer_y = y;
    if snapshot.eq_visible {
        y += EQ_HEIGHT;
    }
    let playlist_y = y;
    if snapshot.playlist_visible {
        y += layout.playlist_height;
    }
    let main_drag_target = drag.target(Point::new(0.0, main_y));
    let equalizer_drag_target = drag.target(Point::new(0.0, equalizer_y));
    let playlist_drag_target = drag.target(Point::new(0.0, playlist_y));
    Box(
        // The offset first: it moves the whole window, clip and fill with
        // it. After a clip, as in Compose, it would move the content inside
        // the clip instead.
        Modifier::empty()
            .offset(
                snap_to_pixel(layout.content_left_inset),
                snap_to_pixel(layout.content_top_inset),
            )
            .size_points(scaled(MAIN_WIDTH, scale), scaled(y, scale))
            .clip_to_bounds()
            .background(Color(0.02, 0.02, 0.03, 1.0)),
        BoxSpec::default(),
        move || {
            MainWindow(
                skin.clone(),
                state,
                skin_state,
                main_drag_target,
                WinampCloseAction::SetStatus,
                scale,
            );
            if snapshot.eq_visible {
                pixel_grid::provide([0., equalizer_y], || {
                    EqualizerWindow(skin.clone(), state, equalizer_drag_target, scale);
                });
            }
            if snapshot.playlist_visible {
                pixel_grid::provide([0., playlist_y], || {
                    PlaylistWindow(
                        PlaylistSkin::of(&skin),
                        state,
                        playlist_drag_target,
                        WinampWindowSize::Fixed(Size::new(
                            scaled(PLAYLIST_WIDTH, scale),
                            scaled(layout.playlist_height, scale),
                        )),
                        scale,
                    );
                });
            }
        },
    );
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct StackedLayout {
    scale: f32,
    playlist_height: f32,
    content_left_inset: f32,
    content_top_inset: f32,
}
#[cfg(any(test, not(target_arch = "wasm32")))]
fn resizable_stacked_layout(
    available_width: f32,
    available_height: f32,
    content_top_inset: f32,
    content_bottom_inset: f32,
    snapshot: &WinampState,
    fallback_scale: f32,
) -> StackedLayout {
    let width_scale = if available_width.is_finite() && available_width > 0.0 {
        available_width / MAIN_WIDTH
    } else {
        fallback_scale
    };
    let base_height =
        main_height(snapshot.main_shaded) + if snapshot.eq_visible { EQ_HEIGHT } else { 0.0 };
    let content_top_inset = if available_height.is_finite() && available_height > 0.0 {
        content_top_inset.clamp(0.0, available_height)
    } else {
        content_top_inset.max(0.0)
    };
    let content_bottom_inset = if available_height.is_finite() && available_height > 0.0 {
        content_bottom_inset.clamp(0.0, available_height)
    } else {
        content_bottom_inset.max(0.0)
    };
    let vertical_insets = if available_height.is_finite() && available_height > 0.0 {
        (content_top_inset + content_bottom_inset).min(available_height)
    } else {
        content_top_inset + content_bottom_inset
    };
    let available_content_height = if available_height.is_finite() && available_height > 0.0 {
        (available_height - vertical_insets).max(0.0)
    } else {
        base_height + PLAYLIST_HEIGHT
    };
    let minimum_skin_height = base_height
        + if snapshot.playlist_visible {
            playlist_min_height()
        } else {
            0.0
        };
    let height_scale = if available_content_height > 0.0 && minimum_skin_height > 0.0 {
        available_content_height / minimum_skin_height
    } else {
        fallback_scale
    };
    let scale = width_scale.min(height_scale).clamp(0.5, 4.0);
    let content_left_inset = if available_width.is_finite() && available_width > 0.0 {
        ((available_width - MAIN_WIDTH * scale).max(0.0)) * 0.5
    } else {
        0.0
    };
    let playlist_height = if snapshot.playlist_visible {
        let available_skin_height = if available_height.is_finite() && available_height > 0.0 {
            available_content_height / scale.max(f32::EPSILON)
        } else {
            base_height + PLAYLIST_HEIGHT
        };
        (available_skin_height - base_height).max(playlist_min_height())
    } else {
        PLAYLIST_HEIGHT
    };
    StackedLayout {
        scale,
        playlist_height,
        content_left_inset,
        content_top_inset,
    }
}
fn fullscreen_stacked_layout(
    available_width: f32,
    available_height: f32,
    snapshot: &WinampState,
    fallback_scale: f32,
) -> StackedLayout {
    let skin_height = stacked_skin_height(snapshot, PLAYLIST_HEIGHT);
    let scale = if available_width.is_finite()
        && available_height.is_finite()
        && available_width > 0.
        && available_height > 0.
    {
        (available_width / MAIN_WIDTH)
            .min(available_height / skin_height)
            .clamp(0.5, 4.)
    } else {
        fallback_scale
    };
    StackedLayout {
        scale,
        playlist_height: PLAYLIST_HEIGHT,
        content_left_inset: ((available_width - MAIN_WIDTH * scale) / 2.).max(0.),
        content_top_inset: 0.,
    }
}
#[cfg(all(feature = "web", target_arch = "wasm32"))]
fn web_stacked_layout(snapshot: &WinampState) -> StackedLayout {
    let fallback_height = stacked_skin_height(snapshot, PLAYLIST_HEIGHT);
    let available =
        web_current_surface_size().unwrap_or_else(|| Size::new(MAIN_WIDTH, fallback_height));
    fullscreen_stacked_layout(available.width, available.height, snapshot, ui_scale())
}
#[cfg(all(feature = "web", target_arch = "wasm32"))]
fn web_current_surface_size() -> Option<Size> {
    let size = cranpose_services::host_surface_size();
    (size.width.is_finite() && size.width > 0.0 && size.height.is_finite() && size.height > 0.0)
        .then(|| Size::new(size.width, size.height))
}
fn stacked_skin_height(snapshot: &WinampState, playlist_height: f32) -> f32 {
    main_height(snapshot.main_shaded)
        + if snapshot.eq_visible { EQ_HEIGHT } else { 0.0 }
        + if snapshot.playlist_visible {
            playlist_height
        } else {
            0.0
        }
}
#[cfg(any(target_os = "android", test))]
fn stacked_surface_width(layout: StackedLayout) -> f32 {
    MAIN_WIDTH * layout.scale
}
#[cfg(any(target_os = "android", test))]
fn stacked_surface_height(snapshot: &WinampState, layout: StackedLayout) -> f32 {
    stacked_skin_height(snapshot, layout.playlist_height) * layout.scale
}
#[cfg(target_os = "android")]
fn android_pointer_screen_position(global_position: Point) -> Point {
    let origin = android_winamp_surface_origin();
    Point::new(origin.x + global_position.x, origin.y + global_position.y)
}
#[derive(Clone, PartialEq)]
struct WinampWindowStackSpec {
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    peer_windows: WinampPeerWindowStates,
    settings_window: WindowState,
    places: WinampWindowPlaces,
    close: WinampCloseAction,
    scale: f32,
    dock: MutableState<WinampDock>,
    snapshot: WinampState,
}
#[derive(Clone, Copy, PartialEq)]
struct WinampWindowPlaces {
    main: WinampInitialWindowPosition,
    equalizer: WinampInitialWindowPosition,
    playlist: WinampInitialWindowPosition,
    settings: WinampInitialWindowPosition,
}
/// What the stack holds, for setting its panes aside while the main window
/// is closed.
#[derive(Clone, Copy, PartialEq)]
struct StackPanes {
    main_visible: bool,
    main_height: f32,
    eq_shown: bool,
    eq_docked: bool,
    playlist_shown: bool,
    playlist_docked: bool,
    peer_windows: WinampPeerWindowStates,
    dock: MutableState<WinampDock>,
    origin: Point,
    scale: f32,
}
/// Winamp's windows stay where they are when its main window is closed. The
/// stack draws the main window and the panes docked under it in one window,
/// so closing it first takes each docked pane out into a window of its own,
/// in the place it held, and the stack's window goes once it holds nothing.
/// Opening the main window again puts back the panes still in their places.
#[composable]
fn MainWindowClosedAside(panes: StackPanes) {
    let was_visible = cranpose_core::remember(|| Rc::new(Cell::new(panes.main_visible)))
        .with(|cell| cell.clone());
    let reopened = panes.main_visible && !was_visible.get();
    was_visible.set(panes.main_visible);
    if panes.main_visible && !reopened {
        return;
    }
    cranpose_core::SideEffect(move || {
        let StackPanes {
            main_visible,
            main_height,
            eq_shown,
            eq_docked,
            playlist_shown,
            playlist_docked,
            peer_windows,
            dock,
            origin,
            scale,
        } = panes;
        let Some(home) = peer_windows.main.position_non_reactive() else {
            return;
        };
        let home = Point::new(home.x + origin.x, home.y + origin.y);
        let main_height = main_height * scale;
        let eq_height = EQ_HEIGHT * scale;
        let eq_slot = Point::new(home.x, home.y + main_height);
        if main_visible {
            let mut below = main_height;
            if eq_shown
                && !eq_docked
                && peer_windows
                    .equalizer
                    .position_non_reactive()
                    .is_some_and(|at| pane_came_back_to_its_slot(at, eq_slot))
            {
                dock.update(|held| held.dock(WinampPane::Equalizer));
                below += eq_height;
            } else if eq_shown && eq_docked {
                below += eq_height;
            }
            let playlist_slot = Point::new(home.x, home.y + below);
            if playlist_shown
                && !playlist_docked
                && peer_windows
                    .playlist
                    .position_non_reactive()
                    .is_some_and(|at| pane_came_back_to_its_slot(at, playlist_slot))
            {
                dock.update(|held| held.dock(WinampPane::Playlist));
            }
            return;
        }
        if eq_docked {
            peer_windows.equalizer.set_position(Some(eq_slot));
            dock.update(|held| held.tear(WinampPane::Equalizer));
        }
        if playlist_docked {
            let below = main_height + if eq_docked { eq_height } else { 0.0 };
            peer_windows
                .playlist
                .set_position(Some(Point::new(home.x, home.y + below)));
            dock.update(|held| held.tear(WinampPane::Playlist));
        }
    });
}
#[composable]
fn WinampWindowStack(spec: WinampWindowStackSpec) {
    let WinampWindowStackSpec {
        skin,
        state,
        skin_state,
        peer_windows,
        settings_window,
        places,
        close,
        scale,
        dock,
        snapshot,
    } = spec;
    let held = dock.get();
    let eq_shown = snapshot.eq_visible;
    let playlist_shown = snapshot.playlist_visible;
    let shaded = snapshot.main_shaded;
    let eq_docked = eq_shown && held.docked(WinampPane::Equalizer);
    let playlist_docked = playlist_shown && held.docked(WinampPane::Playlist);
    let stack = stack_size::valid(peer_windows.stack.get());
    let playlist_height = stack.height;
    let stack_scale = scale * stack.width / MAIN_WIDTH;
    let stack_width = MAIN_WIDTH;
    let stack_height = main_height(shaded)
        + if eq_docked { EQ_HEIGHT } else { 0.0 }
        + if playlist_docked {
            playlist_height
        } else {
            0.0
        };
    let navigation_visible = snapshot.navigation.visible();
    let (player_frame, window_height, frame_scale) = navigation::desktop_frame(
        stack_width * stack_scale,
        stack_height * stack_scale,
        navigation_visible,
    );
    let stack_width = stack_width * stack_scale;
    let player_scale = stack_scale * frame_scale;
    let origin = Point::new(player_frame.x / player_scale, player_frame.y / player_scale);
    if !pixel_grid::same_surface_size(
        peer_windows.main.size_non_reactive(),
        Size::new(stack_width, window_height),
        cranpose_ui::density().density(),
    ) {
        peer_windows
            .main
            .set_size(Size::new(stack_width, window_height));
    }
    MainWindowClosedAside(StackPanes {
        main_visible: snapshot.main_visible,
        main_height: main_height(shaded),
        eq_shown,
        eq_docked,
        playlist_shown,
        playlist_docked,
        peer_windows,
        dock,
        origin: Point::new(player_frame.x, player_frame.y),
        scale: player_scale,
    });
    let main_visible = snapshot.main_visible;
    let display_text_color = skin.display_text_color;
    let background = if navigation_visible {
        #[cfg(not(target_arch = "wasm32"))]
        {
            mobile::theme::colors().background
        }
        #[cfg(target_arch = "wasm32")]
        {
            skin_corner_color(&skin)
        }
    } else {
        Color::TRANSPARENT
    };
    Box(
        Modifier::empty()
            .window(
                winamp_window_config(WinampWindowPlacement {
                    title: CRANAMP_WINAMP_MAIN_TITLE,
                    initial_position: places.main,
                    state: peer_windows.main,
                })
                .with_visible(main_visible || eq_docked || playlist_docked),
            )
            .size_points(stack_width, window_height)
            .background(background),
        BoxSpec::default(),
        move || {
            if main_visible {
                let main_skin = skin.clone();
                Box(
                    Modifier::empty().absolute_offset(player_frame.x, player_frame.y),
                    BoxSpec::default(),
                    move || {
                        MainWindow(
                            main_skin.clone(),
                            state,
                            skin_state,
                            WinampDragTarget::Native,
                            close,
                            player_scale,
                        );
                    },
                );
            }
            if eq_shown {
                // Docked or not, the pane is composed here, once. The window
                // modifier is what pulls it out: with it the subtree draws in
                // an OS window of its own, without it inside the stack's, and
                // the node keeps its state and its effects either way. The
                // pixel grid starts where the pane does, so the seam between
                // two panes lands on one physical pixel.
                let offset = Point::new(origin.x, origin.y + main_height(shaded));
                let pane_scale = if eq_docked { player_scale } else { scale };
                let eq_skin = skin.clone();
                Box(
                    if eq_docked {
                        Modifier::empty()
                    } else {
                        Modifier::empty().window(winamp_window_config(WinampWindowPlacement {
                            title: CRANAMP_WINAMP_EQUALIZER_TITLE,
                            initial_position: places.equalizer,
                            state: peer_windows.equalizer,
                        }))
                    },
                    BoxSpec::default(),
                    move || {
                        pixel_grid::provide(
                            [
                                if eq_docked { offset.x } else { 0.0 },
                                if eq_docked { offset.y } else { 0.0 },
                            ],
                            || {
                                EqualizerWindow(
                                    eq_skin.clone(),
                                    state,
                                    if eq_docked {
                                        WinampDragTarget::Tearable {
                                            pane: WinampPane::Equalizer,
                                            dock,
                                            offset,
                                            main_window: peer_windows.main,
                                            state: peer_windows.equalizer,
                                        }
                                    } else {
                                        WinampDragTarget::Dockable {
                                            pane: WinampPane::Equalizer,
                                            dock,
                                            main_window: peer_windows.main,
                                            state: peer_windows.equalizer,
                                            dock_slots: pane_dock_slots(
                                                WinampPane::Equalizer,
                                                player_frame,
                                                main_height(shaded) * player_scale,
                                            ),
                                        }
                                    },
                                    pane_scale,
                                );
                            },
                        );
                    },
                );
            }
            if playlist_shown {
                let offset = Point::new(
                    origin.x,
                    origin.y + main_height(shaded) + if eq_docked { EQ_HEIGHT } else { 0.0 },
                );
                let pane_scale = if playlist_docked { player_scale } else { scale };
                let pl_skin = skin.clone();
                Box(
                    if playlist_docked {
                        Modifier::empty()
                    } else {
                        Modifier::empty().window(
                            winamp_window_config(WinampWindowPlacement {
                                title: CRANAMP_WINAMP_PLAYLIST_TITLE,
                                initial_position: places.playlist,
                                state: peer_windows.playlist,
                            })
                            // Only its corner resizes it, in Winamp's
                            // steps; the system's frame would not keep to
                            // them.
                            .with_min_size(
                                scaled(playlist_size::BASE_WIDTH, scale),
                                scaled(playlist_size::BASE_HEIGHT, scale),
                            ),
                        )
                    },
                    BoxSpec::default(),
                    move || {
                        pixel_grid::provide(
                            [
                                if playlist_docked { offset.x } else { 0.0 },
                                if playlist_docked { offset.y } else { 0.0 },
                            ],
                            || {
                                PlaylistWindow(
                                    PlaylistSkin::of(&pl_skin),
                                    state,
                                    if playlist_docked {
                                        WinampDragTarget::Tearable {
                                            pane: WinampPane::Playlist,
                                            dock,
                                            offset,
                                            main_window: peer_windows.main,
                                            state: peer_windows.playlist,
                                        }
                                    } else {
                                        WinampDragTarget::Dockable {
                                            pane: WinampPane::Playlist,
                                            dock,
                                            main_window: peer_windows.main,
                                            state: peer_windows.playlist,
                                            dock_slots: pane_dock_slots(
                                                WinampPane::Playlist,
                                                player_frame,
                                                main_height(shaded) * player_scale,
                                            ),
                                        }
                                    },
                                    if playlist_docked {
                                        WinampWindowSize::Stacked {
                                            size: Size::new(
                                                scaled(MAIN_WIDTH, pane_scale),
                                                scaled(playlist_height, pane_scale),
                                            ),
                                            windows: peer_windows,
                                            base_scale: scale,
                                            above: main_height(shaded)
                                                + if eq_docked { EQ_HEIGHT } else { 0. },
                                            side_margin: if navigation_visible {
                                                navigation::SIDE_MARGIN
                                            } else {
                                                0.
                                            },
                                        }
                                    } else {
                                        WinampWindowSize::State(peer_windows.playlist)
                                    },
                                    pane_scale,
                                );
                            },
                        );
                    },
                );
            }
            #[cfg(not(target_arch = "wasm32"))]
            if navigation_visible {
                mobile::reflection::FloorReflection(
                    background,
                    player_frame,
                    stack_width,
                    window_height,
                );
                mobile::DesktopNavigation(state, stack_width, window_height - navigation::HEIGHT);
            }
        },
    );
    if snapshot.settings_open && snapshot.navigation == Navigation::External {
        Box(
            Modifier::empty().window(
                winamp_window_config(WinampWindowPlacement {
                    title: CRANAMP_WINAMP_SETTINGS_TITLE,
                    initial_position: places.settings,
                    state: settings_window,
                })
                .with_focus(cranpose::WindowFocus::Always),
            ),
            BoxSpec::default(),
            move || {
                SettingsPanel(
                    state,
                    skin_state,
                    display_text_color,
                    0.0,
                    0.0,
                    SettingsPanelDrag::Window,
                    scale,
                );
            },
        );
    }
}
#[composable]
pub fn WinampStandaloneApp() {
    let scale = pixel_grid::desktop_scale(cranpose_ui::density().density());
    let state = cranpose_core::rememberMutableStateOf(|| WinampState {
        navigation: Navigation::Desktop(false),
        ..initial_winamp_state()
    });
    let peer_windows = cranpose_core::remember(move || WinampPeerWindowStates::restored(scale))
        .with(|windows| *windows);
    let previous_scale = peer_windows.scale.get_non_reactive();
    if previous_scale != scale {
        let size = peer_windows.playlist.size_non_reactive();
        peer_windows.playlist.set_size(Size::new(
            size.width * scale / previous_scale,
            size.height * scale / previous_scale,
        ));
        peer_windows
            .equalizer
            .set_size(Size::new(EQ_WIDTH * scale, EQ_HEIGHT * scale));
        peer_windows.scale.set(scale);
    }
    let settings_window = rememberWindowState(SETTINGS_WIDTH, SETTINGS_HEIGHT);
    let dock = cranpose_core::rememberMutableStateOf(WinampDock::default);
    let skin_state = rememberWinampSkin(state);
    WinampRuntimeEffects(state, peer_windows, skin_state);
    let snapshot = state.get();
    if snapshot.closed {
        return;
    }
    let skin = match skin_state.get() {
        Ok(skin) => skin,
        Err(error) => {
            WinampSkinError(error);
            return;
        }
    };
    let stack = WinampWindowStackSpec {
        skin,
        state,
        skin_state,
        peer_windows,
        settings_window,
        places: WinampWindowPlaces {
            main: WinampInitialWindowPosition::Screen(default_main_position()),
            equalizer: WinampInitialWindowPosition::Screen(default_equalizer_position()),
            playlist: WinampInitialWindowPosition::Screen(default_playlist_position()),
            settings: WinampInitialWindowPosition::Screen(default_settings_position()),
        },
        close: WinampCloseAction::CloseApp,
        scale,
        dock,
        snapshot,
    };
    #[cfg(not(target_arch = "wasm32"))]
    mobile::DesktopWorkspace(stack);
    #[cfg(target_arch = "wasm32")]
    WinampWindowStack(stack);
}
#[composable]
fn MainWindow(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    drag_target: WinampDragTarget,
    close_action: WinampCloseAction,
    scale: f32,
) {
    let shaded = state.get().main_shaded;
    let region = if shaded {
        Modifier::empty()
    } else {
        region_clip::modifier(&skin.regions, "Normal", scale)
    };
    Box(
        winamp_window_modifier(MAIN_WIDTH, main_height(shaded), scale, drag_target).then(region),
        BoxSpec::default(),
        move || {
            if shaded {
                MainShadeStrip(
                    skin.clone(),
                    state,
                    skin_state,
                    drag_target,
                    close_action,
                    scale,
                );
            } else {
                MainWindowFace(
                    skin.clone(),
                    state,
                    skin_state,
                    drag_target,
                    close_action,
                    scale,
                );
            }
            PopupMenuDismissLayer(state);
        },
    );
}
/// The main window's height: the full face, or the title bar alone when it is
/// rolled up.
fn main_height(shaded: bool) -> f32 {
    if shaded {
        MAIN_SHADE_HEIGHT
    } else {
        MAIN_HEIGHT
    }
}
#[composable]
fn MainWindowFace(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    drag_target: WinampDragTarget,
    close_action: WinampCloseAction,
    scale: f32,
) {
    let snapshot = state.get();
    Sprite(skin.main.clone(), MAIN_WINDOW, 0.0, 0.0, scale);
    Sprite(
        skin.titlebar.clone(),
        MAIN_TITLE_BAR_SELECTED,
        0.0,
        0.0,
        scale,
    );
    CursorRegions(
        skin.cursors.clone(),
        main_window_cursor_areas().to_vec(),
        scale,
    );
    WindowDragHandle(drag_target, MAIN_TITLE_DRAG_HIT_AREA, scale);
    MainTitleButtons(
        skin.titlebar.clone(),
        state,
        skin_state,
        drag_target,
        close_action,
        scale,
    );
    let status_sprite = match snapshot.playback {
        PlaybackState::Stopped => STATUS_STOPPED,
        PlaybackState::Playing => STATUS_PLAYING,
        PlaybackState::Paused => STATUS_PAUSED,
    };
    Sprite(
        skin.playpaus.clone(),
        status_sprite,
        POS_STATUS.0,
        POS_STATUS.1,
        scale,
    );
    ClassicVisualizer(
        state,
        skin.viscolor,
        skin.bitmap_mode.spectrum_background(skin.viscolor),
        POS_VISUALIZER,
        vis::Field::Full,
        vis::WIDTH,
        scale,
    );
    if snapshot.playback != PlaybackState::Stopped {
        for (i, digit) in time_digits(snapshot.elapsed_seconds).iter().enumerate() {
            let pos = POS_TIME_DIGITS[i];
            Sprite(
                skin.numbers.clone(),
                digit_rect(*digit),
                pos.0,
                pos.1,
                scale,
            );
        }
    }
    let title = main_display_title(&snapshot);
    let title_description = title.clone();
    let title_scroll = cranpose_core::rememberMutableStateOf(|| 0.0f32);
    let scrolled_title = cranpose_core::rememberMutableStateOf(String::new);
    if scrolled_title.get_non_reactive() != title_description {
        scrolled_title.set(title_description.clone());
        title_scroll.set(0.0);
    }
    let title_phase = snapshot.title_marquee_phase + title_scroll.get();
    let title = track_text_window(
        title,
        snapshot.playback == PlaybackState::Playing,
        title_phase,
    );
    BitmapWinampText(
        skin.text.clone(),
        title,
        title_description,
        SystemTextBox {
            x: POS_MAIN_TRACK_TEXT.0,
            y: POS_MAIN_TRACK_TEXT.1,
            width: MAIN_TRACK_TEXT_WIDTH,
            height: bitmap_font::HEIGHT as f32,
            scale,
        },
    );
    SongTitleScroll(
        ControlRect::new(
            POS_MAIN_TRACK_TEXT.0,
            POS_MAIN_TRACK_TEXT.1,
            MAIN_TRACK_TEXT_WIDTH,
            WINAMP_SYSTEM_LINE_HEIGHT,
            scale,
        ),
        title_scroll,
        state,
    );
    // The media service does not expose bitrate/sample rate; leave them blank.
    Sprite(
        skin.monoster.clone(),
        MONO_OFF,
        POS_MONO.0,
        POS_MONO.1,
        scale,
    );
    Sprite(
        skin.monoster.clone(),
        if snapshot.current_index.is_some() {
            STEREO_ON
        } else {
            STEREO_OFF
        },
        POS_STEREO.0,
        POS_STEREO.1,
        scale,
    );
    Sprite(
        skin.posbar.clone(),
        POSBAR_BG,
        POS_POSBAR.0,
        POS_POSBAR.1,
        scale,
    );
    let posbar_pressed = cranpose_core::rememberMutableStateOf(|| false);
    let position_drag = cranpose_core::rememberMutableStateOf(|| None::<f32>);
    let display_position = position_drag.get().unwrap_or(snapshot.position);
    let position_thumb_x = slider_thumb_x(display_position, POSBAR_BG.2, POSBAR_THUMB.2);
    let posbar_thumb_sprite = if posbar_pressed.get() {
        POSBAR_THUMB_ACTIVE
    } else {
        POSBAR_THUMB
    };
    Sprite(
        skin.posbar.clone(),
        posbar_thumb_sprite,
        POS_POSBAR.0 + position_thumb_x,
        POS_POSBAR.1,
        scale,
    );
    {
        let position_drag_change = position_drag;
        let position_drag_commit = position_drag;
        let snapshot_duration = snapshot.duration_seconds;
        DragSlider(
            "Playback position",
            ControlRect::new(POS_POSBAR.0, POS_POSBAR.1, POSBAR_BG.2, POSBAR_BG.3, scale),
            display_position,
            POSBAR_THUMB.2,
            move |fraction| {
                position_drag_change.set(Some(fraction));
            },
            move |dragging| {
                posbar_pressed.set(dragging);
                if !dragging {
                    let Some(fraction) = position_drag_commit.get_non_reactive() else {
                        return;
                    };
                    position_drag_commit.set(None);
                    commit_seek(state, fraction, snapshot_duration);
                }
            },
        );
    }
    TransportButtons(skin.cbuttons.clone(), state, scale);
    let volume_pressed = cranpose_core::rememberMutableStateOf(|| false);
    let volume_drag = cranpose_core::rememberMutableStateOf(|| None::<f32>);
    let display_volume = volume_drag.get().unwrap_or(snapshot.volume);
    let vol_frame = slider_frame(display_volume, VOLUME_FRAMES);
    Sprite(
        skin.volume.clone(),
        (
            0.0,
            vol_frame as f32 * VOLUME_BG_STRIDE,
            VOLUME_BG_WIDTH,
            VOLUME_BG_HEIGHT,
        ),
        POS_VOLUME.0,
        POS_VOLUME.1,
        scale,
    );
    let volume_thumb_x = slider_thumb_x(display_volume, VOLUME_BG_WIDTH, VOLUME_THUMB.2);
    let volume_thumb_sprite = if volume_pressed.get() {
        VOLUME_THUMB_ACTIVE
    } else {
        VOLUME_THUMB
    };
    Sprite(
        skin.volume.clone(),
        volume_thumb_sprite,
        POS_VOLUME.0 + volume_thumb_x,
        POS_VOLUME.1 + 1.0,
        scale,
    );
    {
        let volume_drag_change = volume_drag;
        let volume_drag_commit = volume_drag;
        DragSlider(
            "Volume",
            ControlRect::new(
                POS_VOLUME.0,
                POS_VOLUME.1,
                VOLUME_BG_WIDTH,
                VOLUME_BG_HEIGHT,
                scale,
            ),
            display_volume,
            VOLUME_THUMB.2,
            move |fraction| {
                volume_drag_change.set(Some(fraction));
                if let Err(error) = audio::set_volume(fraction) {
                    state.update(|s| s.status = error);
                }
            },
            move |dragging| {
                volume_pressed.set(dragging);
                if !dragging {
                    let Some(fraction) = volume_drag_commit.get_non_reactive() else {
                        return;
                    };
                    volume_drag_commit.set(None);
                    state.update(|s| {
                        s.volume = fraction;
                    });
                }
            },
        );
    }
    let balance_pressed = cranpose_core::rememberMutableStateOf(|| false);
    let balance_drag = cranpose_core::rememberMutableStateOf(|| None::<f32>);
    let display_balance = balance_drag.get().unwrap_or(snapshot.balance);
    let bal_frame = slider_frame(display_balance, BALANCE_FRAMES);
    Sprite(
        skin.balance.clone(),
        (
            BALANCE_BG_X,
            bal_frame as f32 * BALANCE_BG_STRIDE,
            BALANCE_BG_WIDTH,
            BALANCE_BG_HEIGHT,
        ),
        POS_BALANCE.0,
        POS_BALANCE.1,
        scale,
    );
    let balance_thumb_x = slider_thumb_x(display_balance, BALANCE_BG_WIDTH, BALANCE_THUMB.2);
    let balance_thumb_sprite = if balance_pressed.get() {
        BALANCE_THUMB_ACTIVE
    } else {
        BALANCE_THUMB
    };
    Sprite(
        skin.balance.clone(),
        balance_thumb_sprite,
        POS_BALANCE.0 + balance_thumb_x,
        POS_BALANCE.1 + 1.0,
        scale,
    );
    {
        let balance_drag_change = balance_drag;
        let balance_drag_commit = balance_drag;
        DragSlider(
            "Balance",
            ControlRect::new(
                POS_BALANCE.0,
                POS_BALANCE.1,
                BALANCE_BG_WIDTH,
                BALANCE_BG_HEIGHT,
                scale,
            ),
            display_balance,
            BALANCE_THUMB.2,
            move |fraction| {
                balance_drag_change.set(Some(fraction));
            },
            move |dragging| {
                balance_pressed.set(dragging);
                if !dragging {
                    let Some(fraction) = balance_drag_commit.get_non_reactive() else {
                        return;
                    };
                    balance_drag_commit.set(None);
                    state.update(|s| match audio::set_balance(fraction) {
                        Ok(()) => s.balance = fraction,
                        Err(error) => s.status = error,
                    });
                }
            },
        );
    }
    let shuffle_normal = if snapshot.shuffle {
        SHUFFLE_ON
    } else {
        SHUFFLE_OFF
    };
    let shuffle_pressed = if snapshot.shuffle {
        SHUFFLE_ON_ACTIVE
    } else {
        SHUFFLE_OFF_ACTIVE
    };
    {
        let state_click = state;
        PressableSprite(
            "Shuffle",
            ButtonSprites {
                image: skin.shufrep.clone(),
                normal: shuffle_normal,
                pressed: shuffle_pressed,
            },
            POS_SHUFFLE.0,
            POS_SHUFFLE.1,
            scale,
            move || {
                state_click.update(|s| {
                    s.shuffle = !s.shuffle;
                    if s.shuffle {
                        refresh_shuffle_order(s);
                    } else {
                        s.shuffle_order.clear();
                    }
                    s.status = if s.shuffle {
                        "Shuffle On".to_string()
                    } else {
                        "Shuffle Off".to_string()
                    };
                });
            },
        );
    }
    let repeat_normal = if snapshot.repeat {
        REPEAT_ON
    } else {
        REPEAT_OFF
    };
    let repeat_pressed = if snapshot.repeat {
        REPEAT_ON_ACTIVE
    } else {
        REPEAT_OFF_ACTIVE
    };
    {
        let state_click = state;
        PressableSprite(
            "Repeat",
            ButtonSprites {
                image: skin.shufrep.clone(),
                normal: repeat_normal,
                pressed: repeat_pressed,
            },
            POS_REPEAT.0,
            POS_REPEAT.1,
            scale,
            move || {
                state_click.update(|s| {
                    s.repeat = !s.repeat;
                    s.status = if s.repeat {
                        "Repeat On".to_string()
                    } else {
                        "Repeat Off".to_string()
                    };
                });
            },
        );
    }
    let eq_normal = if snapshot.eq_visible {
        EQ_BUTTON_ON
    } else {
        EQ_BUTTON_OFF
    };
    let eq_pressed = if snapshot.eq_visible {
        EQ_BUTTON_ON_ACTIVE
    } else {
        EQ_BUTTON_OFF_ACTIVE
    };
    {
        let state_click = state;
        PressableSprite(
            "Show equalizer",
            ButtonSprites {
                image: skin.shufrep.clone(),
                normal: eq_normal,
                pressed: eq_pressed,
            },
            POS_EQ_BUTTON.0,
            POS_EQ_BUTTON.1,
            scale,
            move || {
                state_click.update(|s| {
                    s.eq_visible = !s.eq_visible;
                    if !s.eq_visible {
                        s.eq_preset_menu_open = false;
                    }
                    s.status = if s.eq_visible {
                        "Equalizer Shown".to_string()
                    } else {
                        "Equalizer Hidden".to_string()
                    };
                });
            },
        );
    }
    let pl_normal = if snapshot.playlist_visible {
        PL_BUTTON_ON
    } else {
        PL_BUTTON_OFF
    };
    let pl_pressed = if snapshot.playlist_visible {
        PL_BUTTON_ON_ACTIVE
    } else {
        PL_BUTTON_OFF_ACTIVE
    };
    {
        let state_click = state;
        PressableSprite(
            "Show playlist",
            ButtonSprites {
                image: skin.shufrep.clone(),
                normal: pl_normal,
                pressed: pl_pressed,
            },
            POS_PL_BUTTON.0,
            POS_PL_BUTTON.1,
            scale,
            move || {
                state_click.update(|s| {
                    s.playlist_visible = !s.playlist_visible;
                    s.status = if s.playlist_visible {
                        "Playlist Shown".to_string()
                    } else {
                        "Playlist Hidden".to_string()
                    };
                });
            },
        );
    }
    {
        let state_click = state;
        let mut hit = MAIN_SKIN_CHOOSER_HIT_AREA;
        if matches!(
            snapshot.navigation,
            Navigation::Mobile(_) | Navigation::MobileAutomatic(_)
        ) {
            hit.2 = hit.2.max(44. / scale);
            hit.3 = hit.3.max(44. / scale);
            hit.0 = MAIN_WIDTH - hit.2;
            hit.1 = (MAIN_SKIN_CHOOSER_HIT_AREA.1 + (MAIN_SKIN_CHOOSER_HIT_AREA.3 - hit.3) * 0.5)
                .clamp(0., MAIN_HEIGHT - hit.3);
        }
        ClickTarget(
            if snapshot.navigation != Navigation::External {
                "Toggle navigation"
            } else {
                "Settings"
            },
            hit.0,
            hit.1,
            hit.2,
            hit.3,
            scale,
            move || {
                state_click.update(|s| {
                    if s.navigation != Navigation::External {
                        s.navigation.toggle();
                        if !s.navigation.visible() {
                            s.settings_open = false;
                            s.studio_open = false;
                            s.library_open = false;
                        }
                        return;
                    }
                    s.settings_open = !s.settings_open;
                    s.status = if s.settings_open {
                        "Settings".to_string()
                    } else {
                        "Settings Closed".to_string()
                    };
                });
            },
        );
    }
    region_clip::HoleInputShields(skin.regions.clone(), "Normal", scale);
}
/// Moves the song to `fraction` of its length, the time shown with it.
fn commit_seek(state: MutableState<WinampState>, fraction: f32, duration: Option<f32>) {
    state.update(|s| {
        s.position = fraction;
        if let Some(duration) = s.duration_seconds.or(duration) {
            s.elapsed_seconds = duration * fraction.clamp(0.0, 1.0);
        }
    });
    if let Err(error) = audio::seek_fraction(fraction) {
        state.update(|s| s.status = error);
    }
}
/// The buttons at the two ends of the main window's title bar, which stay
/// where they are when the window is rolled up.
#[composable]
fn MainTitleButtons(
    titlebar: ImageBitmap,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    drag_target: WinampDragTarget,
    close_action: WinampCloseAction,
    scale: f32,
) {
    let shaded = state.get().main_shaded;
    PressableSprite(
        "Open skin file",
        ButtonSprites {
            image: titlebar.clone(),
            normal: MAIN_OPTIONS_BUTTON,
            pressed: MAIN_OPTIONS_BUTTON_SELECTED,
        },
        POS_OPTIONS_BUTTON.0,
        POS_OPTIONS_BUTTON.1,
        scale,
        move || open_skin_file(state, skin_state),
    );
    PressableSprite(
        "Minimize player",
        ButtonSprites {
            image: titlebar.clone(),
            normal: MAIN_MINIMIZE_BUTTON,
            pressed: MAIN_MINIMIZE_BUTTON_SELECTED,
        },
        POS_MINIMIZE_BUTTON.0,
        POS_MINIMIZE_BUTTON.1,
        scale,
        move || state.update(|s| s.status = "Minimize".to_string()),
    );
    let (shade, shade_pressed) = if shaded {
        (MAIN_UNSHADE_BUTTON, MAIN_UNSHADE_BUTTON_SELECTED)
    } else {
        (MAIN_SHADE_BUTTON, MAIN_SHADE_BUTTON_SELECTED)
    };
    PressableSprite(
        "Toggle window shade",
        ButtonSprites {
            image: titlebar.clone(),
            normal: shade,
            pressed: shade_pressed,
        },
        POS_SHADE_BUTTON.0,
        POS_SHADE_BUTTON.1,
        scale,
        move || toggle_main_shade(state, drag_target),
    );
    PressableSprite(
        "Close player",
        ButtonSprites {
            image: titlebar,
            normal: MAIN_CLOSE_BUTTON,
            pressed: MAIN_CLOSE_BUTTON_SELECTED,
        },
        POS_CLOSE_BUTTON.0,
        POS_CLOSE_BUTTON.1,
        scale,
        move || {
            state.update(|s| match close_action {
                WinampCloseAction::SetStatus => {
                    s.status = "Close".to_string();
                }
                WinampCloseAction::CloseApp => {
                    s.closed = true;
                    s.status = "Closed".to_string();
                }
            });
        },
    );
}
/// Rolls the main window up into its title bar, or back down. In a shared
/// canvas the windows hanging under it follow its bottom edge, so a docked
/// stack stays docked; the desktop's stack is sized from the state.
fn toggle_main_shade(state: MutableState<WinampState>, drag_target: WinampDragTarget) {
    let snapshot = state.get_non_reactive();
    if let WinampDragTarget::Inline(drag) = drag_target {
        drag.windows
            .follow_main_height(&snapshot, main_height(!snapshot.main_shaded));
    }
    state.update(|s| s.main_shaded = !s.main_shaded);
}
/// The mini transport drawn into the rolled-up title bar, with what each
/// part of it does.
type PlayerAction = fn(MutableState<WinampState>);
const SHADE_TRANSPORT: [(SpriteRect, PlayerAction); 6] = [
    (SHADE_PREVIOUS_HIT_AREA, previous_track),
    (SHADE_PLAY_HIT_AREA, play_or_resume),
    (SHADE_PAUSE_HIT_AREA, pause_playback),
    (SHADE_STOP_HIT_AREA, stop_playback),
    (SHADE_NEXT_HIT_AREA, next_track),
    (SHADE_EJECT_HIT_AREA, open_audio_files),
];
/// The main window rolled up into its title bar, Winamp's windowshade mode:
/// the skin's strip, which draws the mini transport itself, with the song's
/// time and a small position bar on it.
#[composable]
fn MainShadeStrip(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    drag_target: WinampDragTarget,
    close_action: WinampCloseAction,
    scale: f32,
) {
    let snapshot = state.get();
    Sprite(
        skin.shade_titlebar.clone(),
        MAIN_SHADE_BAR_SELECTED,
        0.0,
        0.0,
        scale,
    );
    CursorRegions(skin.cursors.clone(), shade_cursor_areas().to_vec(), scale);
    WindowDragHandle(drag_target, MAIN_SHADE_DRAG_HIT_AREA, scale);
    MainTitleButtons(
        skin.shade_titlebar.clone(),
        state,
        skin_state,
        drag_target,
        close_action,
        scale,
    );
    if snapshot.playback != PlaybackState::Stopped {
        for (x, glyph) in shade_time_glyphs(snapshot.elapsed_seconds) {
            let (source_x, source_y) = bitmap_font::source(glyph);
            Sprite(
                skin.shade_text.clone(),
                (
                    source_x as f32,
                    source_y as f32,
                    bitmap_font::WIDTH as f32,
                    bitmap_font::HEIGHT as f32,
                ),
                POS_SHADE_TIME.0 + x,
                POS_SHADE_TIME.1,
                scale,
            );
        }
    }
    ClassicVisualizer(
        state,
        skin.viscolor,
        skin.bitmap_mode.spectrum_background(skin.viscolor),
        POS_SHADE_VISUALIZER,
        vis::Field::Shade,
        vis::SHADE_WIDTH,
        scale,
    );
    for (index, (area, action)) in SHADE_TRANSPORT.into_iter().enumerate() {
        ClickTarget(
            [
                "Previous track",
                "Play",
                "Pause",
                "Stop",
                "Next track",
                "Open audio files",
            ][index],
            area.0,
            area.1,
            area.2,
            area.3,
            scale,
            move || action(state),
        );
    }
    Sprite(
        skin.shade_titlebar.clone(),
        SHADE_POSBAR_BG,
        POS_SHADE_POSBAR.0,
        POS_SHADE_POSBAR.1,
        scale,
    );
    let position_drag = cranpose_core::rememberMutableStateOf(|| None::<f32>);
    let display_position = position_drag.get().unwrap_or(snapshot.position);
    Sprite(
        skin.shade_titlebar.clone(),
        SHADE_POSBAR_THUMB,
        POS_SHADE_POSBAR.0
            + slider_thumb_x(display_position, SHADE_POSBAR_BG.2, SHADE_POSBAR_THUMB.2),
        POS_SHADE_POSBAR.1,
        scale,
    );
    let duration = snapshot.duration_seconds;
    DragSlider(
        "Playback position",
        ControlRect::new(
            POS_SHADE_POSBAR.0,
            POS_SHADE_POSBAR.1,
            SHADE_POSBAR_BG.2,
            SHADE_POSBAR_BG.3,
            scale,
        ),
        display_position,
        SHADE_POSBAR_THUMB.2,
        move |fraction| position_drag.set(Some(fraction)),
        move |dragging| {
            if dragging {
                return;
            }
            if let Some(fraction) = position_drag.get_non_reactive() {
                position_drag.set(None);
                commit_seek(state, fraction, duration);
            }
        },
    );
}
/// The rolled-up title bar's time, each character with its offset: minutes
/// and seconds in the text font, around the colon the strip's artwork has.
fn shade_time_glyphs(elapsed_seconds: f32) -> [(f32, char); 4] {
    let [minute_tens, minute_ones, second_tens, second_ones] =
        time_digits(elapsed_seconds).map(|digit| char::from(b'0' + digit));
    [
        (7.0, minute_tens),
        (12.0, minute_ones),
        (20.0, second_tens),
        (25.0, second_ones),
    ]
}
#[composable]
fn EqualizerWindow(
    skin: WinampSkin,
    state: MutableState<WinampState>,
    drag_target: WinampDragTarget,
    scale: f32,
) {
    let snapshot = state.get();
    Box(
        winamp_window_modifier(EQ_WIDTH, EQ_HEIGHT, scale, drag_target)
            .then(region_clip::modifier(&skin.regions, "Equalizer", scale)),
        BoxSpec::default(),
        move || {
            Sprite(skin.eqmain.clone(), EQ_WINDOW, 0.0, 0.0, scale);
            Sprite(skin.eqmain.clone(), EQ_TITLE_BAR_SELECTED, 0.0, 0.0, scale);
            Sprite(
                skin.eqmain.clone(),
                EQ_GRAPH_BG,
                POS_EQ_GRAPH_BG.0,
                POS_EQ_GRAPH_BG.1,
                scale,
            );
            Sprite(
                skin.eqmain.clone(),
                EQ_PREAMP_LINE,
                POS_EQ_PREAMP_LINE.0,
                POS_EQ_GRAPH_BG.1 + eq_graph::preamp_y(snapshot.eq_values[0]) as f32,
                scale,
            );
            EqCurve(snapshot.eq_values, skin.eqmain.clone(), scale);
            CursorRegions(skin.cursors.clone(), equalizer_cursor_areas(), scale);
            WindowDragHandle(drag_target, EQ_TITLE_DRAG_HIT_AREA, scale);
            {
                let state_click = state;
                PressableSprite(
                    "Hide equalizer",
                    ButtonSprites {
                        image: skin.eqmain.clone(),
                        normal: EQ_CLOSE_BUTTON,
                        pressed: EQ_CLOSE_BUTTON_SELECTED,
                    },
                    POS_EQ_CLOSE_BUTTON.0,
                    POS_EQ_CLOSE_BUTTON.1,
                    scale,
                    move || {
                        state_click.update(|s| {
                            s.eq_visible = false;
                            s.eq_preset_menu_open = false;
                            s.status = "Equalizer Hidden".to_string();
                        });
                    },
                );
            }
            let eq_on_normal = if snapshot.eq_enabled {
                EQ_ON_BUTTON_ON
            } else {
                EQ_ON_BUTTON_OFF
            };
            let eq_on_pressed = if snapshot.eq_enabled {
                EQ_ON_BUTTON_ON_SELECTED
            } else {
                EQ_ON_BUTTON_OFF_SELECTED
            };
            {
                let state_click = state;
                PressableSpriteHitArea(
                    "Enable equalizer",
                    ButtonSprites {
                        image: skin.eqmain.clone(),
                        normal: eq_on_normal,
                        pressed: eq_on_pressed,
                    },
                    PressableSpriteLayout {
                        sprite_x: POS_EQ_ON_BUTTON.0,
                        sprite_y: POS_EQ_ON_BUTTON.1,
                        hit_area: EQ_ON_BUTTON_HIT_AREA,
                    },
                    scale,
                    move || {
                        state_click.update(|s| {
                            s.eq_enabled = !s.eq_enabled;
                            if let Err(error) = audio::set_equalizer(s.eq_enabled, s.eq_values) {
                                s.status = error;
                                return;
                            }
                            s.status = if s.eq_enabled {
                                "EQ On".to_string()
                            } else {
                                "EQ Off".to_string()
                            };
                        });
                    },
                );
            }
            let eq_auto_normal = if snapshot.eq_auto {
                EQ_AUTO_BUTTON_ON
            } else {
                EQ_AUTO_BUTTON_OFF
            };
            let eq_auto_pressed = if snapshot.eq_auto {
                EQ_AUTO_BUTTON_ON_SELECTED
            } else {
                EQ_AUTO_BUTTON_OFF_SELECTED
            };
            {
                let state_click = state;
                PressableSpriteHitArea(
                    "Automatic equalizer",
                    ButtonSprites {
                        image: skin.eqmain.clone(),
                        normal: eq_auto_normal,
                        pressed: eq_auto_pressed,
                    },
                    PressableSpriteLayout {
                        sprite_x: POS_EQ_AUTO_BUTTON.0,
                        sprite_y: POS_EQ_AUTO_BUTTON.1,
                        hit_area: EQ_AUTO_BUTTON_HIT_AREA,
                    },
                    scale,
                    move || {
                        state_click.update(|s| {
                            s.eq_auto = !s.eq_auto;
                            s.status = if s.eq_auto {
                                "EQ Auto On".to_string()
                            } else {
                                "EQ Auto Off".to_string()
                            };
                        });
                    },
                );
            }
            {
                let state_click = state;
                PressableSpriteHitArea(
                    "Equalizer presets",
                    ButtonSprites {
                        image: skin.eqmain.clone(),
                        normal: EQ_PRESETS_BUTTON,
                        pressed: EQ_PRESETS_BUTTON_SELECTED,
                    },
                    PressableSpriteLayout {
                        sprite_x: POS_EQ_PRESETS_BUTTON.0,
                        sprite_y: POS_EQ_PRESETS_BUTTON.1,
                        hit_area: EQ_PRESETS_BUTTON_HIT_AREA,
                    },
                    scale,
                    move || {
                        state_click.update(|s| {
                            s.eq_preset_menu_open = !s.eq_preset_menu_open;
                            s.status = if s.eq_preset_menu_open {
                                "EQ Presets".to_string()
                            } else {
                                "EQ Presets Closed".to_string()
                            };
                        });
                    },
                );
            }
            for (index, slider_x) in EQ_SLIDER_XS.iter().copied().enumerate() {
                let thumb_x = EQ_THUMB_XS[index];
                let eq_pressed = cranpose_core::rememberMutableStateOf(|| false);
                let eq_drag = cranpose_core::rememberMutableStateOf(|| None::<f32>);
                let value = eq_drag.get().unwrap_or(snapshot.eq_values[index]);
                let artwork_value = slider_frame(value, EQ_SLIDER_BG_FRAMES) as f32
                    / (EQ_SLIDER_BG_FRAMES - 1) as f32;
                let thumb_extent = EQ_SLIDER_TRACK_HEIGHT - EQ_SLIDER_THUMB_TRAVEL;
                let thumb_y = EQ_SLIDER_BG_Y
                    + vertical_slider_thumb_y(artwork_value, EQ_SLIDER_TRACK_HEIGHT, thumb_extent);
                let eq_thumb_sprite = if eq_pressed.get() {
                    EQ_SLIDER_THUMB_SELECTED
                } else {
                    EQ_SLIDER_THUMB
                };
                Sprite(
                    skin.eqmain.clone(),
                    eq_slider_bg_rect(value),
                    slider_x,
                    EQ_SLIDER_BG_Y,
                    scale,
                );
                Sprite(
                    skin.eqmain.clone(),
                    eq_thumb_sprite,
                    thumb_x,
                    thumb_y + EQ_SLIDER_THUMB_Y_OFFSET,
                    scale,
                );
                let eq_drag_change = eq_drag;
                let eq_drag_commit = eq_drag;
                let state_drag = state;
                let state_commit = state;
                VerticalDragSlider(
                    if index == 0 {
                        "Preamp".to_string()
                    } else {
                        format!("Equalizer band {index}")
                    },
                    ControlRect::new(
                        slider_x,
                        EQ_SLIDER_BG_Y,
                        EQ_SLIDER_BG.2,
                        EQ_SLIDER_TRACK_HEIGHT,
                        scale,
                    ),
                    value,
                    thumb_extent,
                    true,
                    move |fraction| {
                        eq_drag_change.set(Some(fraction));
                        let snapshot = state_drag.get_non_reactive();
                        let mut values = snapshot.eq_values;
                        values[index] = fraction;
                        if let Err(error) = audio::set_equalizer(snapshot.eq_enabled, values) {
                            state_drag.update(|s| s.status = error);
                        }
                    },
                    move |dragging| {
                        eq_pressed.set(dragging);
                        if !dragging {
                            let Some(fraction) = eq_drag_commit.get_non_reactive() else {
                                return;
                            };
                            eq_drag_commit.set(None);
                            state_commit.update(|s| {
                                s.eq_values[index] = fraction;
                                if let Err(error) = audio::set_equalizer(s.eq_enabled, s.eq_values)
                                {
                                    s.status = error;
                                }
                            });
                        }
                    },
                );
            }
            region_clip::HoleInputShields(skin.regions.clone(), "Equalizer", scale);
            PopupMenuDismissLayer(state);
            if snapshot.eq_preset_menu_open {
                EqPresetMenu(state, skin.display_text_color, scale);
            }
        },
    );
}
#[composable]
fn EqPresetMenu(state: MutableState<WinampState>, display_text_color: [u8; 4], scale: f32) {
    let rows = eq_preset_menu_rows();
    let width = EQ_PRESET_MENU_COLUMN_WIDTH * EQ_PRESET_MENU_COLUMNS as f32;
    let row_height = EQ_PRESET_MENU_ROW_HEIGHT;
    let height = row_height * rows as f32;
    let x = EQ_PRESET_MENU_X;
    let y = EQ_PRESET_MENU_Y;
    FilledRect(x, y, width, height, scale, Color(0.01, 0.015, 0.012, 1.0));
    FilledRect(x, y, width, 1.0, scale, Color(0.30, 0.42, 0.50, 1.0));
    FilledRect(
        x + EQ_PRESET_MENU_COLUMN_WIDTH,
        y,
        1.0,
        height,
        scale,
        Color(0.12, 0.20, 0.24, 1.0),
    );
    for (index, preset) in EQ_PRESETS.iter().copied().enumerate() {
        let column = index / rows;
        let row = index % rows;
        let row_x = x + EQ_PRESET_MENU_COLUMN_WIDTH * column as f32;
        let row_y = y + row_height * row as f32;
        if row > 0 {
            FilledRect(
                row_x,
                row_y,
                EQ_PRESET_MENU_COLUMN_WIDTH,
                1.0,
                scale,
                Color(0.12, 0.20, 0.24, 1.0),
            );
        }
        SystemWinampText(
            preset.label.to_string(),
            row_x + 5.0,
            row_y + 3.0,
            EQ_PRESET_MENU_COLUMN_WIDTH - 8.0,
            row_height,
            scale,
            display_text_color,
        );
        let state_click = state;
        ClickTarget(
            preset.label,
            row_x,
            row_y,
            EQ_PRESET_MENU_COLUMN_WIDTH,
            row_height,
            scale,
            move || {
                apply_eq_preset(state_click, preset);
            },
        );
    }
}
fn apply_eq_preset(state: MutableState<WinampState>, preset: EqPreset) {
    state.update(|s| {
        s.eq_enabled = true;
        s.eq_preset_menu_open = false;
        s.eq_values = preset.values;
        if let Err(error) = audio::set_equalizer(s.eq_enabled, s.eq_values) {
            s.status = error;
            return;
        }
        s.status = format!("EQ Preset {}", preset.label);
    });
}
fn eq_preset_menu_rows() -> usize {
    EQ_PRESETS.len().div_ceil(EQ_PRESET_MENU_COLUMNS)
}
const SETTINGS_WIDTH: f32 = 300.0;
const SETTINGS_HEIGHT: f32 = 500.0;
const SETTINGS_BG: Color = Color(0.07, 0.08, 0.11, 1.0);
const SETTINGS_CARD: Color = Color(0.13, 0.15, 0.19, 1.0);
const SETTINGS_CARD_ACTIVE: Color = Color(0.16, 0.31, 0.54, 1.0);
const SETTINGS_ACCENT: Color = Color(0.24, 0.50, 0.95, 1.0);
#[cfg(not(target_arch = "wasm32"))]
const SETTINGS_GOOD: Color = Color(0.30, 0.70, 0.46, 1.0);
#[cfg(not(target_arch = "wasm32"))]
const SETTINGS_WARN: Color = Color(0.92, 0.70, 0.30, 1.0);
#[cfg(not(target_arch = "wasm32"))]
const SETTINGS_DANGER: Color = Color(0.90, 0.42, 0.42, 1.0);
const SETTINGS_TEXT: Color = Color(0.93, 0.95, 0.98, 1.0);
const SETTINGS_TEXT_DIM: Color = Color(0.60, 0.65, 0.73, 1.0);
fn settings_text_style(size_sp: f32, color: Color) -> TextStyle {
    TextStyle::from_span_style(SpanStyle {
        color: Some(color),
        font_size: TextUnit::Sp(size_sp),
        ..SpanStyle::default()
    })
}
#[composable]
fn SettingsActionButton(label: String, fill: Color, on_click: impl Fn() + 'static) {
    Button(
        Modifier::empty()
            .fill_max_width()
            .background(fill)
            .rounded_corners(8.0)
            .padding(9.0),
        ButtonSpec::default(),
        on_click,
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                settings_text_style(12.0, SETTINGS_TEXT),
            );
        },
    );
}
#[composable]
fn SettingsHeader(state: MutableState<WinampState>) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::default()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                "Settings",
                Modifier::empty().padding(2.0),
                settings_text_style(17.0, SETTINGS_TEXT),
            );
            let state_close = state;
            Button(
                Modifier::empty()
                    .background(SETTINGS_CARD)
                    .rounded_corners(6.0)
                    .padding(7.0),
                ButtonSpec::default(),
                move || state_close.update(|s| s.settings_open = false),
                || {
                    Text(
                        "X",
                        Modifier::empty(),
                        settings_text_style(12.0, SETTINGS_TEXT),
                    );
                },
            );
        },
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
#[composable]
fn SettingsSyncSection(state: MutableState<WinampState>) {
    use cranpose_coroflow::StateFlowCollect;

    let status = crate::sync::runtime::status_flow().collectAsState().get();
    let merged = crate::sync::runtime::merged().collectAsState().get();
    let config = crate::sync::runtime::config_snapshot();
    let enabled = config.as_ref().map(|c| c.enabled).unwrap_or(false);
    let folder = config.as_ref().and_then(|c| c.folder.clone());
    let own_id = config
        .as_ref()
        .map(|c| c.device_id.clone())
        .unwrap_or_default();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "SYNC",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
            let (color, line) = sync_status_display(&status);
            Text(line, Modifier::empty(), settings_text_style(12.0, color));
            Text(
                "Saves track titles, play counts, listening positions and a device ID in your chosen folder. Anyone with folder access can read them. Audio files stay in place.",
                Modifier::empty().fill_max_width(),
                settings_text_style(12.0, SETTINGS_TEXT_DIM),
            );
            {
                let state_toggle = state;
                let label = if enabled {
                    "Turn off sync".to_string()
                } else {
                    "Turn on sync".to_string()
                };
                let fill = if enabled {
                    SETTINGS_CARD
                } else {
                    SETTINGS_ACCENT
                };
                SettingsActionButton(label, fill, move || {
                    let status = crate::sync::runtime::set_enabled(!enabled);
                    state_toggle.update(|s| s.status = status.summary());
                });
            }
            Text(
                match &folder {
                    Some(path) => format!("Folder: {}", shorten_sync_folder(path)),
                    None => "No sync folder chosen yet".to_string(),
                },
                Modifier::empty(),
                settings_text_style(10.0, SETTINGS_TEXT_DIM),
            );
            {
                let state_pick = state;
                let label = if folder.is_some() {
                    "Change sync folder…".to_string()
                } else {
                    "Choose sync folder…".to_string()
                };
                SettingsActionButton(label, SETTINGS_CARD, move || sync_pick_folder(state_pick));
            }
            if let Some(merged) = merged.as_ref() {
                if !merged.devices.is_empty() {
                    Text(
                        "Devices",
                        Modifier::empty(),
                        settings_text_style(11.0, SETTINGS_TEXT_DIM),
                    );
                    for device in merged.devices.iter().take(4) {
                        let suffix = if device.device_id == own_id {
                            "  (this device)"
                        } else {
                            ""
                        };
                        Text(
                            format!("• {} · {}{}", device.label, device.platform, suffix),
                            Modifier::empty(),
                            settings_text_style(11.0, SETTINGS_TEXT),
                        );
                    }
                }
            }
        },
    );
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_status_display(status: &crate::sync::SyncStatus) -> (Color, String) {
    use crate::sync::SyncStatus;
    match status {
        SyncStatus::Active => (SETTINGS_GOOD, "● Syncing".to_string()),
        SyncStatus::ReceiveOnly => (
            SETTINGS_WARN,
            "● Receive-only (folder is read-only)".to_string(),
        ),
        SyncStatus::Disabled => (SETTINGS_TEXT_DIM, "○ Off".to_string()),
        SyncStatus::NotConfigured => (SETTINGS_TEXT_DIM, "○ Choose a folder to start".to_string()),
        SyncStatus::Error(message) => (SETTINGS_DANGER, format!("● {message}")),
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn shorten_sync_folder(path: &str) -> String {
    let parts: Vec<&str> = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .take(2)
        .collect();
    match parts.as_slice() {
        [last, parent] => format!("…/{parent}/{last}"),
        [only] => only.to_string(),
        _ => path.to_string(),
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn sync_pick_folder(state: MutableState<WinampState>) {
    state.update(|s| {
        s.pending_sync_folder_pick = true;
        s.status = "Choose a sync folder…".to_string();
    });
}
#[composable]
fn SettingsSkinsSection(state: MutableState<WinampState>, skin_state: WinampSkinState) {
    let active_path = state.get().skin_path.clone();
    let skins = list_library_skins();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            Text(
                "SKINS",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
            for skin in &skins {
                let is_active = match &skin.path {
                    Some(path) => active_path.as_deref() == Some(path.to_string_lossy().as_ref()),
                    None => active_path.is_none(),
                };
                let fill = if is_active {
                    SETTINGS_CARD_ACTIVE
                } else {
                    SETTINGS_CARD
                };
                let state_click = state;
                let skin_click = skin_state;
                let chosen = skin.clone();
                let label = skin.label.clone();
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .background(fill)
                        .rounded_corners(6.0)
                        .padding(8.0)
                        .clickable(move |_| apply_library_skin(state_click, skin_click, &chosen)),
                    BoxSpec::default(),
                    move || {
                        Text(
                            label.clone(),
                            Modifier::empty(),
                            settings_text_style(12.0, SETTINGS_TEXT),
                        );
                    },
                );
            }
            #[cfg(target_arch = "wasm32")]
            if let Some(path) = active_path
                .as_ref()
                .filter(|p| p.starts_with("cranamp.skin.v1/"))
            {
                let key = path.clone();
                SettingsActionButton("Remove selected skin".into(), SETTINGS_CARD, move || {
                    match browser_skins::remove(cranpose_services::preferences().as_ref(), &key) {
                        Ok(()) => apply_library_skin(
                            state,
                            skin_state,
                            &LibrarySkin {
                                label: BUNDLED_SKIN_LABEL.into(),
                                path: None,
                            },
                        ),
                        Err(error) => {
                            state.update(|s| s.status = format!("Skin removal failed: {error}"))
                        }
                    }
                });
            }
            let state_add = state;
            let skin_add = skin_state;
            SettingsActionButton("+ Add skin…".to_string(), SETTINGS_ACCENT, move || {
                open_skin_file(state_add, skin_add)
            });
        },
    );
}
#[cfg(all(target_os = "android", not(feature = "store")))]
#[composable]
fn SettingsUpdateSection(_state: MutableState<WinampState>) {
    let update_status = cranpose::rememberAppUpdateState();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "UPDATES",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
            Text(
                app_update_status_line(&update_status.get()),
                Modifier::empty(),
                settings_text_style(12.0, SETTINGS_TEXT),
            );
            match update_status.get() {
                cranpose::AppUpdateStatus::Available { package } => {
                    SettingsActionButton(
                        format!("Download & install v{}", package.version),
                        SETTINGS_ACCENT,
                        move || {
                            let _ = cranpose::install_app_update(&package);
                        },
                    );
                }
                cranpose::AppUpdateStatus::Checking
                | cranpose::AppUpdateStatus::Downloading { .. }
                | cranpose::AppUpdateStatus::Verifying
                | cranpose::AppUpdateStatus::AwaitingConfirmation
                | cranpose::AppUpdateStatus::Installing => {}
                _ => {
                    SettingsActionButton(
                        "Check for updates".to_string(),
                        SETTINGS_ACCENT,
                        move || {
                            let source = cranpose::GitHubReleaseUpdate::new(
                                "samoylenkodmitry/cranamp",
                                env!("CARGO_PKG_VERSION"),
                                ".apk",
                            );
                            let _ = cranpose::check_for_app_update(&source);
                        },
                    );
                }
            }
        },
    );
}
#[cfg(all(target_os = "android", not(feature = "store")))]
fn app_update_status_line(status: &cranpose::AppUpdateStatus) -> String {
    match status {
        cranpose::AppUpdateStatus::Idle => {
            format!("Current version v{}", env!("CARGO_PKG_VERSION"))
        }
        cranpose::AppUpdateStatus::Checking => "Checking GitHub for updates...".to_string(),
        cranpose::AppUpdateStatus::UpToDate => {
            format!("Up to date (v{})", env!("CARGO_PKG_VERSION"))
        }
        cranpose::AppUpdateStatus::Available { package } => {
            format!("Update available: v{}", package.version)
        }
        cranpose::AppUpdateStatus::Downloading { downloaded, total } => match total {
            Some(total) if *total > 0 => {
                format!(
                    "Downloading update... {}%",
                    downloaded.saturating_mul(100) / total
                )
            }
            _ => format!("Downloading update... {downloaded} bytes"),
        },
        cranpose::AppUpdateStatus::Verifying => {
            "Checking the download against its digest...".to_string()
        }
        cranpose::AppUpdateStatus::AwaitingConfirmation => {
            "Waiting for install confirmation...".to_string()
        }
        cranpose::AppUpdateStatus::Installing => "Launching installer...".to_string(),
        cranpose::AppUpdateStatus::Error(error) => format!("Update error: {error}"),
    }
}
#[cfg(all(
    not(target_os = "android"),
    not(target_arch = "wasm32"),
    not(feature = "store")
))]
#[composable]
fn SettingsUpdateSection(state: MutableState<WinampState>) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "UPDATES",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
            Text(
                format!("Current version v{}", env!("CARGO_PKG_VERSION")),
                Modifier::empty(),
                settings_text_style(12.0, SETTINGS_TEXT),
            );
            let state_click = state;
            SettingsActionButton(
                "View releases on GitHub".to_string(),
                SETTINGS_CARD,
                move || {
                    let opened = open_releases_page();
                    state_click.update(|s| {
                        s.status = if opened {
                            "Opened releases page".to_string()
                        } else {
                            "See github.com/samoylenkodmitry/cranamp/releases".to_string()
                        };
                    });
                },
            );
        },
    );
}
#[cfg(all(target_arch = "wasm32", not(feature = "store")))]
#[composable]
fn SettingsUpdateSection(_state: MutableState<WinampState>) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        || {
            Text(
                "UPDATES",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
            Text(
                "Reload the page for the latest web build.",
                Modifier::empty(),
                settings_text_style(11.0, SETTINGS_TEXT_DIM),
            );
        },
    );
}
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
#[cfg(not(feature = "store"))]
fn open_releases_page() -> bool {
    cranpose_services::default_uri_handler()
        .open_uri("https://github.com/samoylenkodmitry/cranamp/releases")
        .is_ok()
}
/// Whether the settings panel moves its window by its title strip.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPanelDrag {
    /// The panel is a window of its own and drags it.
    Window,
    /// The panel sits inside another window.
    Fixed,
}
#[composable]
fn SettingsPanel(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    text_color: [u8; 4],
    _origin_x: f32,
    _origin_y: f32,
    drag: SettingsPanelDrag,
    scale: f32,
) {
    let with_drag = drag == SettingsPanelDrag::Window;
    let _ = text_color;
    let page = cranpose_core::rememberMutableStateOf(about::Page::default);
    let link_error = cranpose_core::rememberMutableStateOf(String::new);
    let scroll = cranpose_ui::rememberScrollState!(0.0);
    let reset_scroll = scroll;
    cranpose_core::LaunchedEffect(page.get(), async move |_| reset_scroll.scroll_to(0.0));
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(SETTINGS_BG)
            .rounded_corners(10.0),
        BoxSpec::default(),
        move || {
            if with_drag {
                WindowDragHandle(
                    WinampDragTarget::Native,
                    (0.0, 0.0, SETTINGS_WIDTH - 30.0, 26.0),
                    scale,
                );
            }
            Column(
                Modifier::empty()
                    .fill_max_size()
                    .vertical_scroll(scroll, false)
                    .padding(14.0),
                ColumnSpec::default().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    SettingsHeader(state);
                    if page.get() != about::Page::Settings {
                        about::Content(page, about::AboutStyle::Panel);
                        return;
                    }
                    SettingsSkinsSection(state, skin_state);
                    SettingsActionButton("Open Skin Studio".into(), SETTINGS_CARD, move || {
                        #[cfg(not(any(
                            target_os = "ios",
                            target_os = "android",
                            target_arch = "wasm32"
                        )))]
                        if !std::env::args().any(|arg| arg == "--touch-preview") {
                            let path = studio_skin_path(state.get_non_reactive().skin_path);
                            match studio::launch(path.as_deref()) {
                                Ok(()) => state.update(|s| {
                                    s.settings_open = false;
                                    s.status = "Opened Skin Studio".into();
                                }),
                                Err(error) => {
                                    state.update(|s| s.status = format!("Skin Studio: {error}"))
                                }
                            }
                            return;
                        }
                        state.update(|s| {
                            s.settings_open = false;
                            s.studio_open = true;
                        });
                    });
                    if state.get().status.to_ascii_lowercase().contains("skin") {
                        Text(
                            state.get().status,
                            Modifier::empty(),
                            settings_text_style(11.0, SETTINGS_TEXT),
                        );
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    SettingsSyncSection(state);
                    #[cfg(not(feature = "store"))]
                    SettingsUpdateSection(state);
                    SettingsActionButton("Privacy policy".into(), SETTINGS_CARD, move || {
                        about::open_link(about::PRIVACY_URL, link_error);
                    });
                    about::LinkError(link_error, about::AboutStyle::Panel);
                    SettingsActionButton("About Cranamp".into(), SETTINGS_CARD, move || {
                        page.set(about::Page::About);
                    });
                },
            );
        },
    );
}
#[composable]
fn SettingsModal(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    text_color: [u8; 4],
    scale: f32,
) {
    if !state.get().settings_open {
        return;
    }
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::default().content_alignment(Alignment::CENTER),
        move || {
            {
                let state_dismiss = state;
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .background(Color(0.0, 0.0, 0.0, 0.55))
                        .clickable(move |_| {
                            state_dismiss.update(|s| s.settings_open = false);
                        }),
                    BoxSpec::default(),
                    || {},
                );
            }
            {
                let state_panel = state;
                let skin_panel = skin_state;
                Box(
                    Modifier::empty()
                        .size_points(
                            scaled(SETTINGS_WIDTH, scale),
                            scaled(SETTINGS_HEIGHT, scale),
                        )
                        .clickable(|_| {}),
                    BoxSpec::default(),
                    move || {
                        SettingsPanel(
                            state_panel,
                            skin_panel,
                            text_color,
                            0.0,
                            0.0,
                            SettingsPanelDrag::Fixed,
                            scale,
                        );
                    },
                );
            }
        },
    );
}
fn native_sprite_tiles(source: SpriteRect, width: f32, height: f32) -> Vec<(SpriteRect, f32, f32)> {
    let mut tiles = Vec::new();
    if source.2 <= 0. || source.3 <= 0. {
        return tiles;
    }
    let mut y = 0.;
    while y < height {
        let mut x = 0.;
        while x < width {
            tiles.push((
                (
                    source.0,
                    source.1,
                    (width - x).min(source.2),
                    (height - y).min(source.3),
                ),
                x,
                y,
            ));
            x += source.2;
        }
        y += source.3;
    }
    tiles
}
/// The parts of a skin the playlist window draws with.
#[derive(Clone, PartialEq)]
struct PlaylistSkin {
    pledit: ImageBitmap,
    palette: SkinPalette,
    text_atlas: ImageBitmap,
    cursors: cursors::SkinCursors,
    visualizer: (VisColor, [u8; 4]),
}
impl PlaylistSkin {
    fn of(skin: &WinampSkin) -> Self {
        Self {
            pledit: skin.pledit.clone(),
            palette: skin.palette,
            text_atlas: skin.text.clone(),
            cursors: skin.cursors.clone(),
            visualizer: (
                skin.viscolor,
                skin.bitmap_mode.spectrum_background(skin.viscolor),
            ),
        }
    }
}
#[composable]
fn PlaylistWindow(
    skin: PlaylistSkin,
    state: MutableState<WinampState>,
    drag_target: WinampDragTarget,
    window_size: WinampWindowSize,
    scale: f32,
) {
    let PlaylistSkin {
        pledit,
        palette,
        text_atlas,
        cursors,
        visualizer,
    } = skin;
    let snapshot = state.get();
    let playlist_list = rememberLazyListState();
    let playlist_scroll_dragging = cranpose_core::rememberMutableStateOf(|| false);
    let search_field = cranpose_core::remember(|| TextFieldState::new("")).with(|field| *field);
    let url_field = cranpose_core::remember(|| TextFieldState::new("")).with(|field| *field);
    let resize_source = match window_size {
        WinampWindowSize::Stacked {
            windows,
            base_scale,
            above,
            side_margin,
            ..
        } => Some(PlaylistSizeSource::Stack {
            windows,
            base_scale,
            above,
            side_margin,
        }),
        _ => PlaylistSizeSource::of(drag_target, scale),
    };
    let window_size = window_size.get();
    let skin_scale = scale.max(f32::EPSILON);
    let width = (window_size.width / skin_scale).max(playlist_size::BASE_WIDTH);
    let height = (window_size.height / skin_scale).max(playlist_size::BASE_HEIGHT);
    let right_shift = playlist_size::right_corner_shift(width);
    let right_x = width - PLAYLIST_RIGHT_TILE.2;
    let bottom_y = height - PLAYLIST_BOTTOM_LEFT_CORNER.3;
    let list_width = (right_x - PLAYLIST_LIST_BG.0).max(1.0);
    let list_height = (bottom_y - PLAYLIST_LIST_BG.1).max(1.0);
    let visible_rows = playlist_visible_row_capacity(list_height, scale);
    let playlist_scroll = PlaylistScrollHandles {
        list: playlist_list,
        dragging: playlist_scroll_dragging,
        max_start: snapshot.playlist.len().saturating_sub(visible_rows),
        row_height: scaled(WINAMP_PLAYLIST_LINE_HEIGHT, scale),
    };
    let title_min_x = PLAYLIST_TOP_LEFT_CORNER.2;
    let title_max_x = (width - PLAYLIST_TOP_RIGHT_CORNER.2 - PLAYLIST_TITLE_BAR.2).max(title_min_x);
    let title_x = ((width - PLAYLIST_TITLE_BAR.2) * 0.5)
        .floor()
        .clamp(title_min_x, title_max_x);
    let scroll_track_x = width - 15.0;
    Box(
        winamp_window_modifier(width, height, scale, drag_target),
        BoxSpec::default(),
        move || {
            let list_bounds = pixel_grid::rect(
                PLAYLIST_LIST_BG.0,
                PLAYLIST_LIST_BG.1,
                list_width,
                list_height,
                scale,
            );
            Box(
                Modifier::empty()
                    .size_points(list_bounds.width, list_bounds.height)
                    .absolute_offset(list_bounds.x, list_bounds.y)
                    .background(skin_color(palette.normal_bg)),
                BoxSpec::default(),
                || {},
            );
            Sprite(pledit.clone(), PLAYLIST_TOP_LEFT_CORNER, 0.0, 0.0, scale);
            TiledSprite(
                pledit.clone(),
                PLAYLIST_TOP_TILE,
                PLAYLIST_TOP_LEFT_CORNER.2,
                0.0,
                width - PLAYLIST_TOP_LEFT_CORNER.2 - PLAYLIST_TOP_RIGHT_CORNER.2,
                PLAYLIST_TOP_TILE.3,
                scale,
            );
            Sprite(pledit.clone(), PLAYLIST_TITLE_BAR, title_x, 0.0, scale);
            {
                let state_click = state;
                PressableSpriteHitArea(
                    "Hide playlist",
                    ButtonSprites {
                        image: pledit.clone(),
                        normal: PLAYLIST_TOP_RIGHT_CORNER,
                        pressed: PLAYLIST_TOP_RIGHT_CORNER,
                    },
                    PressableSpriteLayout {
                        sprite_x: width - PLAYLIST_TOP_RIGHT_CORNER.2,
                        sprite_y: 0.0,
                        hit_area: playlist_close_button_area(width),
                    },
                    scale,
                    move || {
                        state_click.update(|s| s.playlist_visible = false);
                    },
                );
            }
            TiledSprite(
                pledit.clone(),
                PLAYLIST_LEFT_TILE,
                0.0,
                PLAYLIST_TOP_LEFT_CORNER.3,
                PLAYLIST_LEFT_TILE.2,
                bottom_y - PLAYLIST_TOP_LEFT_CORNER.3,
                scale,
            );
            TiledSprite(
                pledit.clone(),
                PLAYLIST_RIGHT_TILE,
                right_x,
                PLAYLIST_TOP_RIGHT_CORNER.3,
                PLAYLIST_RIGHT_TILE.2,
                bottom_y - PLAYLIST_TOP_RIGHT_CORNER.3,
                scale,
            );
            // Winamp's footer: its corners at each end, the footer tile
            // repeated between them, and the visualizer panel beside the
            // right corner once there is room for it.
            TiledSprite(
                pledit.clone(),
                PLAYLIST_BOTTOM_TILE,
                playlist_size::FOOTER_LEFT_WIDTH,
                bottom_y,
                right_shift,
                PLAYLIST_BOTTOM_TILE.3,
                scale,
            );
            if let Some(visualizer_x) = playlist_size::visualizer_x(width) {
                Sprite(
                    pledit.clone(),
                    PLAYLIST_VISUALIZER_BG,
                    visualizer_x,
                    bottom_y,
                    scale,
                );
            }
            Sprite(
                pledit.clone(),
                PLAYLIST_BOTTOM_LEFT_CORNER,
                0.0,
                bottom_y,
                scale,
            );
            Sprite(
                pledit.clone(),
                PLAYLIST_BOTTOM_RIGHT_CORNER,
                width - PLAYLIST_BOTTOM_RIGHT_CORNER.2,
                bottom_y,
                scale,
            );
            // With the main window closed, Winamp draws its visualizer in the
            // panel, clipped to the panel's 72 columns.
            if let Some(panel_x) =
                playlist_size::visualizer_x(width).filter(|_| !snapshot.main_visible)
            {
                ClassicVisualizer(
                    state,
                    visualizer.0,
                    visualizer.1,
                    (
                        panel_x + MINI_VISUALIZER_OFFSET.0,
                        bottom_y + MINI_VISUALIZER_OFFSET.1,
                    ),
                    vis::Field::Full,
                    MINI_VISUALIZER_COLUMNS,
                    scale,
                );
            }
            CursorRegions(
                cursors.clone(),
                playlist_cursor_areas(PlaylistCursorLayout {
                    width,
                    height,
                    list_height,
                    scroll_track_x,
                })
                .to_vec(),
                scale,
            );
            PlaylistScrollbar(
                pledit.clone(),
                scroll_track_x,
                list_height,
                playlist_scroll,
                scale,
            );
            PlaylistEntries(
                palette,
                state,
                snapshot.clone(),
                playlist_scroll,
                list_width,
                list_height,
                scale,
            );
            PlaylistFooterReadouts(
                snapshot.clone(),
                bottom_y,
                right_shift,
                scale,
                text_atlas.clone(),
            );
            PlaylistFooterControls(state, bottom_y, right_shift, scale);
            if snapshot.playlist_search_visible {
                PlaylistSearchOverlay(
                    palette,
                    state,
                    snapshot.clone(),
                    search_field,
                    list_width,
                    scale,
                );
            }
            if snapshot.url_input_mode.is_some() {
                UrlInputOverlay(
                    palette,
                    state,
                    snapshot.clone(),
                    url_field,
                    list_width,
                    scale,
                );
            }
            WindowDragHandle(drag_target, (0.0, 0.0, width, PLAYLIST_DRAG_AREA.3), scale);
            PlaylistResizeHandle(
                resize_source,
                (
                    width - PLAYLIST_RESIZE_HANDLE,
                    height - PLAYLIST_RESIZE_HANDLE,
                    PLAYLIST_RESIZE_HANDLE,
                    PLAYLIST_RESIZE_HANDLE,
                ),
                scale,
            );
            PopupMenuDismissLayer(state);
            if let Some(menu) = snapshot.playlist_menu {
                PlaylistMenu(
                    palette,
                    state,
                    menu,
                    PlaylistMenuLayout {
                        window_width: width,
                        bottom_y,
                        scale,
                    },
                );
            }
        },
    );
}
#[composable]
fn PlaylistScrollbar(
    pledit: ImageBitmap,
    scroll_track_x: f32,
    list_height: f32,
    playlist_scroll: PlaylistScrollHandles,
    scale: f32,
) {
    let scroll = playlist_scroll.fraction();
    let scroll_y = PLAYLIST_LIST_BG.1
        + vertical_slider_thumb_y_down(scroll, list_height, PLAYLIST_SCROLL_HANDLE.3);
    let scroll_pressed = cranpose_core::rememberMutableStateOf(|| false);
    let scroll_handle_sprite = if scroll_pressed.get() {
        PLAYLIST_SCROLL_HANDLE_SELECTED
    } else {
        PLAYLIST_SCROLL_HANDLE
    };
    Sprite(
        pledit,
        scroll_handle_sprite,
        scroll_track_x,
        scroll_y,
        scale,
    );
    PlaylistScrollbarInput(
        scroll_track_x,
        list_height,
        playlist_scroll,
        scroll_pressed,
        scale,
    );
}
#[composable]
fn PlaylistScrollbarInput(
    scroll_track_x: f32,
    list_height: f32,
    playlist_scroll: PlaylistScrollHandles,
    scroll_pressed: MutableState<bool>,
    scale: f32,
) {
    VerticalDragSlider(
        "Playlist scroll position",
        ControlRect::new(
            scroll_track_x - PLAYLIST_SCROLL_HIT_PAD_X,
            PLAYLIST_LIST_BG.1,
            PLAYLIST_SCROLL_TRACK.2 + PLAYLIST_SCROLL_HIT_PAD_X * 2.0,
            list_height,
            scale,
        ),
        playlist_scroll.fraction(),
        PLAYLIST_SCROLL_HANDLE.3,
        false,
        move |fraction| playlist_scroll.scroll_to(fraction),
        move |dragging| {
            scroll_pressed.set(dragging);
            playlist_scroll.dragging.set(dragging);
        },
    );
}
#[composable]
fn PlaylistScrollSync(
    state: MutableState<WinampState>,
    saved_fraction: f32,
    total_rows: usize,
    visible_rows: usize,
    scroll: PlaylistScrollHandles,
) {
    let last_saved = cranpose_core::remember(|| None::<f32>);
    let fraction = scroll.fraction();
    let last_fraction = cranpose_core::rememberUpdatedState(fraction);
    cranpose_core::DisposableEffect(scroll.list, move |scope| {
        scope.on_dispose(move || {
            scroll.list.stop_scroll_animation();
            if state.is_alive() && last_fraction.is_alive() {
                state.update(|s| s.playlist_scroll = last_fraction.get_non_reactive());
            }
            set_playlist_scroll_drag_active(false);
        })
    });
    let moving = scroll.list.is_scroll_in_progress() || scroll.dragging.get();
    cranpose_core::SideEffect(move || {
        set_playlist_scroll_drag_active(moving);
        if state.get_non_reactive().playlist_visible_rows != visible_rows {
            state.update(|s| s.playlist_visible_rows = visible_rows);
        }
        if last_saved.with(|last| *last != Some(saved_fraction)) {
            last_saved.update(|last| *last = Some(saved_fraction));
            scroll.scroll_to(saved_fraction);
        } else if !moving
            && scroll.list.total_items_count() == total_rows
            && (fraction - saved_fraction).abs() > f32::EPSILON
        {
            last_saved.update(|last| *last = Some(fraction));
            state.update(|s| s.playlist_scroll = fraction);
        }
    });
}
#[composable]
fn PlaylistEntries(
    palette: SkinPalette,
    state: MutableState<WinampState>,
    snapshot: WinampState,
    scroll: PlaylistScrollHandles,
    list_width: f32,
    list_height: f32,
    scale: f32,
) {
    let visible_rows = playlist_visible_row_capacity(list_height, scale);
    let top = scaled(WINAMP_PLAYLIST_TEXT_Y, scale);
    let bottom =
        (scaled(list_height, scale) - top - visible_rows as f32 * scroll.row_height).max(0.0);
    PlaylistScrollSync(
        state,
        snapshot.playlist_scroll,
        snapshot.playlist.len(),
        visible_rows,
        scroll,
    );
    Box(
        Modifier::empty()
            .size_points(scaled(list_width, scale), scaled(list_height, scale))
            .absolute_offset(
                scaled(PLAYLIST_LIST_BG.0, scale),
                scaled(PLAYLIST_LIST_BG.1, scale),
            )
            .clip_to_bounds()
            .stable_semantics(|config| config.content_description = Some("Playlist".into())),
        BoxSpec::default(),
        move || {
            if snapshot.playlist.is_empty() {
                PlaylistWinampText(
                    snapshot.status.clone(),
                    WINAMP_PLAYLIST_TEXT_X,
                    WINAMP_PLAYLIST_TEXT_Y,
                    (list_width - 8.0).max(1.0),
                    WINAMP_PLAYLIST_LINE_HEIGHT,
                    scale,
                    palette.normal,
                );
            }
            let snapshot = Rc::new(snapshot.clone());
            cranpose_ui::LazyColumn(
                Modifier::empty().fill_max_size(),
                scroll.list,
                cranpose_ui::LazyColumnSpec::default().content_padding(
                    cranpose_ui::PaddingValues {
                        top,
                        bottom,
                        ..Default::default()
                    },
                ),
                move |scope| {
                    scope.items(LazyItems::new(snapshot.playlist.len()), move |row| {
                        PlaylistEntry(palette, state, snapshot.clone(), row, list_width, scale);
                    });
                },
            );
        },
    );
}
#[composable]
fn PlaylistEntry(
    palette: SkinPalette,
    state: MutableState<WinampState>,
    snapshot: Rc<WinampState>,
    row: usize,
    list_width: f32,
    scale: f32,
) {
    let track = &snapshot.playlist[row];
    let current = snapshot.current_index == Some(row);
    let selected = snapshot.selected_indices.contains(&row);
    let row_height = WINAMP_PLAYLIST_LINE_HEIGHT;
    let line_width = (list_width - WINAMP_PLAYLIST_TEXT_X - 4.0).max(1.0);
    let color = if current {
        palette.current
    } else {
        palette.normal
    };
    let duration = playlist_duration_text(track.duration_seconds);
    let duration_width = duration
        .as_deref()
        .map(playlist_duration_column_width)
        .unwrap_or(0.0);
    let title_width = playlist_title_column_width(line_width, duration_width);
    let title = if current && snapshot.playback == PlaybackState::Playing {
        marquee_system_text(
            track.display_title().to_string(),
            title_width,
            snapshot.title_marquee_phase,
        )
    } else {
        track.display_title().to_string()
    };
    let label = track.display_title().to_string();
    Box(
        Modifier::empty().size_points(scaled(list_width, scale), scaled(row_height, scale)),
        BoxSpec::default(),
        move || {
            if selected {
                let selection_height = WINAMP_PLAYLIST_SELECTION_HEIGHT.min(row_height).max(1.0);
                FilledRect(
                    2.0,
                    (row_height - selection_height) * 0.5 + WINAMP_PLAYLIST_SELECTION_Y_OFFSET,
                    list_width - 4.0,
                    selection_height,
                    scale,
                    skin_color(palette.selected_bg),
                );
            }
            PlaylistWinampText(
                title.clone(),
                WINAMP_PLAYLIST_TEXT_X,
                0.0,
                title_width,
                row_height,
                scale,
                color,
            );
            if let Some(duration) = duration.clone() {
                let background = if selected {
                    palette.selected_bg
                } else {
                    palette.normal_bg
                };
                let mut secondary = color;
                for component in 0..3 {
                    secondary[component] =
                        ((color[component] as u16 * 4 + background[component] as u16) / 5) as u8;
                }
                PlaylistWinampText(
                    duration,
                    WINAMP_PLAYLIST_TEXT_X + line_width - duration_width,
                    0.0,
                    duration_width,
                    row_height,
                    scale,
                    secondary,
                );
            }
            PlaylistRowClickTarget(
                label.clone(),
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: list_width,
                    height: row_height,
                },
                scale,
                row,
                move |modifiers| handle_playlist_row_click(state, row, modifiers),
            );
        },
    );
}
#[cfg(any(test, not(target_arch = "wasm32")))]
fn playlist_min_height() -> f32 {
    145.0
}
#[composable]
fn PlaylistFooterReadouts(
    snapshot: WinampState,
    bottom_y: f32,
    right_shift: f32,
    scale: f32,
    atlas: ImageBitmap,
) {
    let summary = playlist_footer_summary(&snapshot);
    BitmapWinampText(
        atlas.clone(),
        summary.clone(),
        summary,
        SystemTextBox {
            x: 132.0 + right_shift,
            y: bottom_y + 10.0,
            width: 72.0,
            height: 6.0,
            scale,
        },
    );
    let elapsed = format_duration_compact(snapshot.elapsed_seconds);
    let width = elapsed.chars().count() as f32 * bitmap_font::WIDTH as f32;
    BitmapWinampText(
        atlas,
        elapsed.clone(),
        elapsed,
        SystemTextBox {
            x: 221.0 + right_shift - width,
            y: bottom_y + 24.0,
            width,
            height: 6.0,
            scale,
        },
    );
}
#[composable]
fn PlaylistSearchOverlay(
    palette: SkinPalette,
    state: MutableState<WinampState>,
    snapshot: WinampState,
    search_field: TextFieldState,
    list_width: f32,
    scale: f32,
) {
    let x = PLAYLIST_LIST_BG.0 + 14.0;
    let y = PLAYLIST_LIST_BG.1 + 34.0;
    let width = (list_width - 28.0).clamp(150.0, 260.0);
    let height = 40.0;
    let query = search_field.text();
    let last_revision = cranpose_core::rememberMutableStateOf(|| 0u64);
    {
        let state_for_sync = state;
        let field_for_sync = search_field;
        let snapshot_query = snapshot.playlist_search_query.clone();
        let snapshot_revision = snapshot.playlist_search_revision;
        let query_for_sync = query.clone();
        cranpose_core::SideEffect(move || {
            if last_revision.get() != snapshot_revision {
                set_text_field_text(&field_for_sync, &snapshot_query);
                last_revision.set(snapshot_revision);
                return;
            }
            if query_for_sync != state_for_sync.get_non_reactive().playlist_search_query {
                state_for_sync.update(|s| {
                    s.playlist_search_query = query_for_sync.clone();
                    apply_playlist_search_filter_in_state(s, &query_for_sync);
                    s.status = format!("Selected {} Match(es)", s.selected_indices.len());
                });
            }
        });
    }
    FilledRect(x, y, width, height, scale, Color(0.01, 0.015, 0.012, 1.0));
    FilledRect(x, y, width, 1.0, scale, Color(0.30, 0.42, 0.50, 1.0));
    FilledRect(
        x,
        y + height - 1.0,
        width,
        1.0,
        scale,
        Color(0.12, 0.20, 0.24, 1.0),
    );
    SystemWinampText(
        "SEARCH".to_string(),
        x + 6.0,
        y + 5.0,
        44.0,
        WINAMP_SYSTEM_LINE_HEIGHT,
        scale,
        palette.normal,
    );
    SystemWinampText(
        "CLOSE".to_string(),
        x + width - 33.0,
        y + 5.0,
        30.0,
        WINAMP_SYSTEM_LINE_HEIGHT,
        scale,
        palette.normal,
    );
    FilledRect(
        x + 6.0,
        y + 18.0,
        width - 12.0,
        14.0,
        scale,
        Color(0.0, 0.0, 0.0, 1.0),
    );
    BasicTextField(
        search_field,
        Modifier::empty()
            .size_points(scaled(width - 16.0, scale), scaled(12.0, scale))
            .absolute_offset(scaled(x + 8.0, scale), scaled(y + 18.0, scale)),
        TextStyle::from_span_style(SpanStyle {
            color: Some(Color(0.72, 0.86, 0.94, 1.0)),
            font_size: TextUnit::Sp(10.0),
            ..SpanStyle::default()
        }),
    );
    {
        let state_click = state;
        ClickTarget(
            "Close search",
            x + width - 38.0,
            y,
            38.0,
            15.0,
            scale,
            move || {
                state_click.update(|s| {
                    s.playlist_search_visible = false;
                });
            },
        );
    }
}
#[composable]
fn UrlInputOverlay(
    palette: SkinPalette,
    state: MutableState<WinampState>,
    snapshot: WinampState,
    url_field: TextFieldState,
    list_width: f32,
    scale: f32,
) {
    let last_revision = cranpose_core::rememberMutableStateOf(|| 0u64);
    {
        let field_for_sync = url_field;
        let revision = snapshot.url_input_revision;
        cranpose_core::SideEffect(move || {
            if last_revision.get() != revision {
                set_text_field_text(&field_for_sync, "");
                last_revision.set(revision);
            }
        });
    }
    let x = PLAYLIST_LIST_BG.0 + 14.0;
    let y = PLAYLIST_LIST_BG.1 + 34.0;
    let width = (list_width - 28.0).clamp(150.0, 260.0);
    let height = 40.0;
    FilledRect(x, y, width, height, scale, Color(0.01, 0.015, 0.012, 1.0));
    FilledRect(x, y, width, 1.0, scale, Color(0.30, 0.42, 0.50, 1.0));
    FilledRect(
        x,
        y + height - 1.0,
        width,
        1.0,
        scale,
        Color(0.12, 0.20, 0.24, 1.0),
    );
    SystemWinampText(
        if snapshot.url_input_mode == Some(UrlInputMode::Folder) {
            "FOLDER URL"
        } else {
            "URL"
        }
        .to_string(),
        x + 6.0,
        y + 5.0,
        width - 80.0,
        WINAMP_SYSTEM_LINE_HEIGHT,
        scale,
        palette.normal,
    );
    SystemWinampText(
        "OPEN".to_string(),
        x + width - 68.0,
        y + 5.0,
        28.0,
        WINAMP_SYSTEM_LINE_HEIGHT,
        scale,
        palette.normal,
    );
    SystemWinampText(
        "CLOSE".to_string(),
        x + width - 33.0,
        y + 5.0,
        30.0,
        WINAMP_SYSTEM_LINE_HEIGHT,
        scale,
        palette.normal,
    );
    FilledRect(
        x + 6.0,
        y + 18.0,
        width - 12.0,
        14.0,
        scale,
        Color(0.0, 0.0, 0.0, 1.0),
    );
    BasicTextField(
        url_field,
        Modifier::empty()
            .size_points(scaled(width - 16.0, scale), scaled(12.0, scale))
            .absolute_offset(scaled(x + 8.0, scale), scaled(y + 18.0, scale))
            .content_description("Media URL"),
        TextStyle::from_span_style(SpanStyle {
            color: Some(Color(0.72, 0.86, 0.94, 1.0)),
            font_size: TextUnit::Sp(10.0),
            ..SpanStyle::default()
        }),
    );
    {
        let state_open = state;
        let field = url_field;
        ClickTarget(
            "Open URL",
            x + width - 72.0,
            y,
            34.0,
            15.0,
            scale,
            move || {
                if state_open.get_non_reactive().url_input_mode == Some(UrlInputMode::Folder) {
                    open_network_folder(state_open, field.text());
                } else {
                    open_url(state_open, field.text());
                }
            },
        );
    }
    {
        let state_close = state;
        ClickTarget(
            "Cancel URL",
            x + width - 38.0,
            y,
            38.0,
            15.0,
            scale,
            move || {
                state_close.update(|s| s.url_input_mode = None);
            },
        );
    }
}
#[composable]
fn PlaylistFooterControls(
    state: MutableState<WinampState>,
    bottom_y: f32,
    right_shift: f32,
    scale: f32,
) {
    // LIST and the little transport sit on the footer's right corner, which
    // moves with the right edge; ADD to MISC sit on the left one.
    let on_right = |area: SpriteRect| (area.0 + right_shift, area.1, area.2, area.3);
    {
        let menu_state = state;
        PlaylistFooterClickTarget(
            "Add music",
            PLAYLIST_ADD_BUTTON_HIT_AREA,
            bottom_y,
            scale,
            move || {
                toggle_playlist_footer_menu(menu_state, PlaylistFooterMenu::Add);
            },
        );
    }
    {
        let menu_state = state;
        PlaylistFooterClickTarget(
            "Remove tracks",
            PLAYLIST_REM_BUTTON_HIT_AREA,
            bottom_y,
            scale,
            move || {
                toggle_playlist_footer_menu(menu_state, PlaylistFooterMenu::Remove);
            },
        );
    }
    {
        let menu_state = state;
        PlaylistFooterClickTarget(
            "Select tracks",
            PLAYLIST_SEL_BUTTON_HIT_AREA,
            bottom_y,
            scale,
            move || {
                toggle_playlist_footer_menu(menu_state, PlaylistFooterMenu::Select);
            },
        );
    }
    {
        let menu_state = state;
        PlaylistFooterClickTarget(
            "Playlist options",
            PLAYLIST_MISC_BUTTON_HIT_AREA,
            bottom_y,
            scale,
            move || {
                toggle_playlist_footer_menu(menu_state, PlaylistFooterMenu::Misc);
            },
        );
    }
    {
        let menu_state = state;
        PlaylistFooterClickTarget(
            "Playlist files",
            on_right(PLAYLIST_LIST_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                toggle_playlist_footer_menu(menu_state, PlaylistFooterMenu::List);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Previous track",
            on_right(PLAYLIST_PREV_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                previous_track(state_click);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Play",
            on_right(PLAYLIST_PLAY_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                play_or_resume(state_click);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Pause",
            on_right(PLAYLIST_PAUSE_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                pause_playback(state_click);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Stop",
            on_right(PLAYLIST_STOP_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                stop_playback(state_click);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Next track",
            on_right(PLAYLIST_NEXT_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                next_track(state_click);
            },
        );
    }
    {
        let state_click = state;
        PlaylistFooterClickTarget(
            "Open audio files",
            on_right(PLAYLIST_EJECT_BUTTON_HIT_AREA),
            bottom_y,
            scale,
            move || {
                close_playlist_menu(state_click);
                open_audio_files(state_click);
            },
        );
    }
}
fn toggle_playlist_footer_menu(state: MutableState<WinampState>, menu: PlaylistFooterMenu) {
    state.update(|s| {
        s.playlist_menu = if s.playlist_menu == Some(menu) {
            None
        } else {
            Some(menu)
        };
    });
}
fn close_playlist_menu(state: MutableState<WinampState>) {
    if state.get_non_reactive().playlist_menu.is_some() {
        state.update(|s| s.playlist_menu = None);
    }
}
fn popup_menu_open(state: &WinampState) -> bool {
    state.playlist_menu.is_some() || state.eq_preset_menu_open
}
/// While a playlist or equalizer preset menu stands open, a press anywhere
/// else in the window this covers closes the menu and does nothing more, as a
/// click outside a Winamp popup menu does. Every window of the player carries
/// one, under its own menus, so a press on another window closes a menu too.
#[composable]
fn PopupMenuDismissLayer(state: MutableState<WinampState>) {
    if !popup_menu_open(&state.get()) {
        return;
    }
    Box(
        Modifier::empty().fill_max_size().clickable(move |_| {
            state.update(|s| {
                s.playlist_menu = None;
                s.eq_preset_menu_open = false;
            });
        }),
        BoxSpec::default(),
        || {},
    );
}
#[composable]
fn PlaylistFooterClickTarget(
    label: impl Into<String>,
    area: SpriteRect,
    bottom_y: f32,
    scale: f32,
    on_click: impl Fn() + 'static,
) {
    let interaction_source = cranpose_ui::rememberMutableInteractionSource();
    let is_pressed = cranpose_ui::collect_is_pressed_as_state(&interaction_source);
    let area = ControlRect::new(area.0, bottom_y + area.1, area.2, area.3, scale);
    if is_pressed.get() {
        FilledRect(
            area.x,
            area.y,
            area.width,
            area.height,
            area.scale,
            Color(0.0, 0.0, 0.0, 0.4),
        );
    }
    PressableClickArea(label, area, interaction_source, on_click);
}
#[composable]
fn PressableClickArea(
    label: impl Into<String>,
    area: ControlRect,
    interaction_source: cranpose_ui::MutableInteractionSource,
    on_click: impl Fn() + 'static,
) {
    let on_click: Rc<dyn Fn()> = Rc::new(on_click);
    let semantics = button_semantics(label.into(), on_click.clone());
    let w = area.scaled_width();
    let h = area.scaled_height();
    Box(
        Modifier::empty()
            .size_points(w, h)
            .absolute_offset(area.scaled_x(), area.scaled_y())
            .press_interaction_source(interaction_source)
            .stable_semantics(semantics)
            .focusable()
            .clickable(move |_| on_click()),
        BoxSpec::default(),
        || {},
    );
}
fn playlist_footer_summary(state: &WinampState) -> String {
    let current = state
        .current_index
        .and_then(|index| state.playlist.get(index))
        .and_then(|track| state.duration_seconds.or(track.duration_seconds))
        .map(format_duration_compact)
        .unwrap_or_else(|| "0:00".to_string());
    let total = playlist_total_duration_seconds(state.playlist.as_slice())
        .map(format_duration_compact)
        .unwrap_or_else(|| "0:00".to_string());
    format!("{current}/{total}")
}
fn playlist_total_duration_seconds(playlist: &[Track]) -> Option<f32> {
    let mut total = 0.0;
    let mut found = false;
    for track in playlist {
        if let Some(duration) = track.duration_seconds.filter(|duration| *duration > 0.0) {
            total += duration;
            found = true;
        }
    }
    found.then_some(total)
}
fn playlist_duration_text(duration_seconds: Option<f32>) -> Option<String> {
    duration_seconds
        .filter(|duration| *duration > 0.0)
        .map(format_duration_compact)
}
fn playlist_visible_row_capacity(list_height: f32, scale: f32) -> usize {
    ((scaled(list_height, scale) - scaled(WINAMP_PLAYLIST_TEXT_Y, scale))
        / scaled(WINAMP_PLAYLIST_LINE_HEIGHT, scale))
    .floor()
    .max(1.0) as usize
}
fn playlist_duration_column_width(duration: &str) -> f32 {
    (duration.chars().count() as f32 * WINAMP_PLAYLIST_ROW_CHAR_WIDTH)
        .ceil()
        .max(30.0)
}
fn playlist_title_column_width(line_width: f32, duration_width: f32) -> f32 {
    if duration_width <= 0.0 {
        return line_width.max(1.0);
    }
    (line_width - duration_width - WINAMP_PLAYLIST_ROW_CHAR_WIDTH * 2.0)
        .max(WINAMP_PLAYLIST_ROW_CHAR_WIDTH)
}
fn format_duration_compact(seconds: f32) -> String {
    let seconds = seconds.max(0.0).round() as u32;
    let hours = seconds / 3600;
    let minutes = (seconds / 60) % 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
#[derive(Clone, Copy, PartialEq)]
struct PlaylistMenuLayout {
    window_width: f32,
    bottom_y: f32,
    scale: f32,
}
#[composable]
fn PlaylistMenu(
    palette: SkinPalette,
    state: MutableState<WinampState>,
    menu: PlaylistFooterMenu,
    layout: PlaylistMenuLayout,
) {
    let items = playlist_footer_menu_items(menu);
    let width = playlist_footer_menu_width(menu);
    let row_height = 14.0;
    let height = row_height * items.len() as f32;
    let x = playlist_footer_menu_x(menu, layout.window_width, width);
    let y = (layout.bottom_y - height - 3.0).max(PLAYLIST_TOP_LEFT_CORNER.3);
    let scale = layout.scale;
    FilledRect(x, y, width, height, scale, Color(0.01, 0.015, 0.012, 1.0));
    FilledRect(x, y, width, 1.0, scale, Color(0.30, 0.42, 0.50, 1.0));
    for (index, item) in items.iter().copied().enumerate() {
        let row_y = y + row_height * index as f32;
        if index > 0 {
            FilledRect(x, row_y, width, 1.0, scale, Color(0.12, 0.20, 0.24, 1.0));
        }
        SystemWinampText(
            item.label.to_string(),
            x + 5.0,
            row_y + 4.0,
            width - 10.0,
            row_height - 4.0,
            scale,
            palette.normal,
        );
        let state_click = state;
        ClickTarget(item.label, x, row_y, width, row_height, scale, move || {
            close_playlist_menu(state_click);
            (item.action)(state_click);
        });
    }
}
fn playlist_footer_menu_items(menu: PlaylistFooterMenu) -> Vec<PlaylistMenuItem> {
    match menu {
        PlaylistFooterMenu::Add => vec![
            PlaylistMenuItem {
                label: "ADD FILES",
                action: add_audio_files,
            },
            PlaylistMenuItem {
                label: "ADD FOLDER",
                action: add_audio_folder,
            },
            PlaylistMenuItem {
                label: "ADD NETWORK",
                action: open_network_folder_prompt,
            },
        ],
        PlaylistFooterMenu::Remove => vec![
            PlaylistMenuItem {
                label: "REM ALL",
                action: remove_all_tracks,
            },
            PlaylistMenuItem {
                label: "DUPLICATES",
                action: remove_duplicate_tracks,
            },
            PlaylistMenuItem {
                label: "SELECTED",
                action: remove_selected_tracks,
            },
            PlaylistMenuItem {
                label: "UNSELECTED",
                action: remove_unselected_tracks,
            },
        ],
        PlaylistFooterMenu::Select => vec![
            PlaylistMenuItem {
                label: "NONE",
                action: select_no_tracks,
            },
            PlaylistMenuItem {
                label: "ALL",
                action: select_all_tracks,
            },
            PlaylistMenuItem {
                label: "SEARCH",
                action: select_search_matches,
            },
            PlaylistMenuItem {
                label: "INVERT",
                action: invert_track_selection,
            },
        ],
        PlaylistFooterMenu::Misc => vec![
            PlaylistMenuItem {
                label: "SORT TITLE",
                action: sort_playlist_by_title,
            },
            PlaylistMenuItem {
                label: "SORT ARTIST",
                action: sort_playlist_by_artist,
            },
            PlaylistMenuItem {
                label: "SORT FILE",
                action: sort_playlist_by_file_name,
            },
            PlaylistMenuItem {
                label: "SORT PATH",
                action: sort_playlist_by_path,
            },
            PlaylistMenuItem {
                label: "SORT EXT",
                action: sort_playlist_by_extension,
            },
            PlaylistMenuItem {
                label: "SORT GENRE",
                action: sort_playlist_by_genre,
            },
            PlaylistMenuItem {
                label: "SORT TIME",
                action: sort_playlist_by_duration,
            },
            PlaylistMenuItem {
                label: "SORT TAG",
                action: sort_playlist_by_tag,
            },
            PlaylistMenuItem {
                label: "RANDOMIZE",
                action: randomize_playlist,
            },
        ],
        PlaylistFooterMenu::List => vec![
            PlaylistMenuItem {
                label: "NEW LIST",
                action: new_playlist,
            },
            PlaylistMenuItem {
                label: "IMPORT M3U",
                action: import_playlist,
            },
            PlaylistMenuItem {
                label: "EXPORT M3U",
                action: export_playlist,
            },
            PlaylistMenuItem {
                label: "OPEN URL",
                action: open_url_prompt,
            },
        ],
    }
}
fn playlist_footer_menu_width(menu: PlaylistFooterMenu) -> f32 {
    match menu {
        PlaylistFooterMenu::Misc => 78.0,
        PlaylistFooterMenu::Remove => 78.0,
        PlaylistFooterMenu::List => 76.0,
        PlaylistFooterMenu::Select => 72.0,
        PlaylistFooterMenu::Add => 88.0,
    }
}
fn playlist_footer_menu_x(menu: PlaylistFooterMenu, window_width: f32, menu_width: f32) -> f32 {
    let button_x = match menu {
        PlaylistFooterMenu::Add => PLAYLIST_ADD_BUTTON_HIT_AREA.0,
        PlaylistFooterMenu::Remove => PLAYLIST_REM_BUTTON_HIT_AREA.0,
        PlaylistFooterMenu::Select => PLAYLIST_SEL_BUTTON_HIT_AREA.0,
        PlaylistFooterMenu::Misc => PLAYLIST_MISC_BUTTON_HIT_AREA.0,
        PlaylistFooterMenu::List => {
            PLAYLIST_LIST_BUTTON_HIT_AREA.0 + playlist_size::right_corner_shift(window_width)
        }
    };
    button_x.clamp(4.0, (window_width - menu_width - 4.0).max(4.0))
}
#[composable]
fn FilledRect(x: f32, y: f32, width: f32, height: f32, scale: f32, color: Color) {
    let bounds = pixel_grid::rect(x, y, width, height, scale);
    Box(
        Modifier::empty()
            .size_points(bounds.width, bounds.height)
            .absolute_offset(bounds.x, bounds.y)
            .background(color),
        BoxSpec::default(),
        || {},
    );
}
#[composable]
fn SystemWinampText(
    text: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    color: [u8; 4],
) {
    StyledSystemWinampText(
        text.clone(),
        text,
        SystemTextBox {
            x,
            y,
            width,
            height,
            scale,
        },
        color,
        WINAMP_SYSTEM_TEXT_METRICS,
    );
}
#[composable]
fn BitmapWinampText(atlas: ImageBitmap, text: String, description: String, layout: SystemTextBox) {
    let bitmap = bitmap_font::render(&atlas, &text, layout.width.max(1.0) as u32);
    cranpose_ui::Image(
        cranpose_ui::BitmapRegionPainter(
            bitmap.clone(),
            Rect {
                x: 0.0,
                y: 0.0,
                width: bitmap.width() as f32,
                height: bitmap.height() as f32,
            },
            cranpose_ui::ImageSampling::Nearest,
        ),
        Some(description),
        Modifier::empty()
            .size_points(
                scaled(layout.width, layout.scale),
                scaled(bitmap_font::HEIGHT as f32, layout.scale),
            )
            .absolute_offset(
                scaled(layout.x, layout.scale),
                scaled(layout.y, layout.scale),
            ),
        Alignment::TOP_START,
        cranpose_ui::ContentScale::FillBounds,
        1.0,
        None,
    );
}
#[composable]
fn PlaylistWinampText(
    text: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    color: [u8; 4],
) {
    let description = text.clone();
    let text = if text.is_ascii() {
        let capacity = (width / 6.0).floor().max(1.0) as usize;
        if text.len() > capacity && capacity >= 4 {
            format!("{}...", &text[..capacity - 3])
        } else {
            text
        }
    } else {
        text
    };
    StyledSystemWinampText(
        text,
        description,
        SystemTextBox {
            x,
            y,
            width,
            height,
            scale,
        },
        color,
        WINAMP_PLAYLIST_TEXT_METRICS,
    );
}
#[composable]
fn StyledSystemWinampText(
    text: String,
    description: String,
    layout: SystemTextBox,
    color: [u8; 4],
    metrics: SystemTextMetrics,
) {
    if let Some(bitmap) = pixel_text::render(
        &text,
        layout.width.max(1.0) as u32,
        layout.height.max(1.0) as u32,
        color,
    ) {
        cranpose_ui::Image(
            cranpose_ui::BitmapRegionPainter(
                bitmap.clone(),
                Rect {
                    x: 0.,
                    y: 0.,
                    width: bitmap.width() as f32,
                    height: bitmap.height() as f32,
                },
                cranpose_ui::ImageSampling::Nearest,
            ),
            Some(description),
            Modifier::empty()
                .size_points(
                    scaled(layout.width, layout.scale),
                    scaled(layout.height, layout.scale),
                )
                .absolute_offset(
                    scaled(layout.x, layout.scale),
                    scaled(layout.y, layout.scale),
                ),
            Alignment::TOP_START,
            cranpose_ui::ContentScale::FillBounds,
            1.0,
            None,
        );
        return;
    }
    let text_y = (layout.height - metrics.line_height).max(0.0) * 0.5;
    Box(
        Modifier::empty()
            .size_points(
                scaled(layout.width, layout.scale),
                scaled(layout.height, layout.scale),
            )
            .absolute_offset(
                scaled(layout.x, layout.scale),
                scaled(layout.y, layout.scale),
            )
            .clip_to_bounds(),
        BoxSpec::default(),
        move || {
            BasicText(
                text.clone(),
                Modifier::empty()
                    .size_points(
                        scaled(layout.width, layout.scale),
                        scaled(metrics.line_height, layout.scale),
                    )
                    .absolute_offset(0.0, scaled(text_y, layout.scale)),
                TextStyle::new(
                    SpanStyle {
                        color: Some(Color::from_rgba_u8(color[0], color[1], color[2], color[3])),
                        font_size: TextUnit::Sp(metrics.font_size * layout.scale),
                        font_family: Some(FontFamily::Monospace),
                        letter_spacing: TextUnit::Sp(0.0),
                        ..SpanStyle::default()
                    },
                    ParagraphStyle {
                        line_height: TextUnit::Sp(metrics.line_height * layout.scale),
                        ..ParagraphStyle::default()
                    },
                ),
                TextOverflow::Clip,
                false,
                1,
                1,
            );
        },
    );
}
#[derive(Clone, Copy, PartialEq)]
struct SystemTextBox {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
}
/// The stretch of the track title the display shows: the marquee window while a
/// track plays or the pointer has scrolled it, and the ellipsis otherwise.
fn track_text_window(title: String, playing: bool, phase: f32) -> String {
    if playing || phase > 0.0 {
        return marquee_system_text(title, MAIN_TRACK_TEXT_WIDTH, phase);
    }
    let capacity = (MAIN_TRACK_TEXT_WIDTH / WINAMP_SYSTEM_MARQUEE_CHAR_WIDTH).floor() as usize;
    if title.chars().count() <= capacity {
        return title;
    }
    format!(
        "{}...",
        title
            .chars()
            .take(capacity.saturating_sub(3))
            .collect::<String>()
    )
}
/// Winamp lets the pointer drag the track title sideways to read past the end
/// of the display, which is why a classic skin names a left-right cursor for
/// it. Dragging holds the marquee still so the text follows the pointer rather
/// than fighting it, and where it is left is where it resumes from.
#[composable]
fn SongTitleScroll(area: ControlRect, scroll: MutableState<f32>, state: MutableState<WinampState>) {
    let anchor = cranpose_core::rememberMutableStateOf(|| None::<(f32, f32, f32)>);
    let step = scaled(WINAMP_SYSTEM_MARQUEE_CHAR_WIDTH, area.scale).max(1.0);
    Box(
        Modifier::empty()
            .size_points(area.scaled_width(), area.scaled_height())
            .absolute_offset(area.scaled_x(), area.scaled_y())
            .pointer_input((), move |scope: PointerInputScope| async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        loop {
                            let event = await_scope.await_pointer_event().await;
                            let phase = state.get_non_reactive().title_marquee_phase;
                            match event.kind {
                                PointerEventKind::Down => {
                                    anchor.set(Some((
                                        event.position.x,
                                        phase,
                                        scroll.get_non_reactive(),
                                    )));
                                    event.consume();
                                }
                                PointerEventKind::Move => {
                                    let Some((from_x, from_phase, from_scroll)) = anchor.get()
                                    else {
                                        continue;
                                    };
                                    if !event.buttons.contains(PointerButton::Primary) {
                                        anchor.set(None);
                                        continue;
                                    }
                                    let travelled = (event.position.x - from_x) / step;
                                    scroll.set(from_scroll + (from_phase - phase) - travelled);
                                    event.consume();
                                }
                                PointerEventKind::Up | PointerEventKind::Cancel => {
                                    anchor.set(None);
                                }
                                _ => {}
                            }
                        }
                    })
                    .await;
            }),
        BoxSpec::default(),
        || {},
    );
}
fn marquee_system_text(text: String, width: f32, phase: f32) -> String {
    let max_chars = (width / WINAMP_SYSTEM_MARQUEE_CHAR_WIDTH).ceil().max(1.0) as usize;
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text;
    }
    let max_offset = char_count - max_chars;
    let offset = ping_pong_offset(phase, max_offset);
    text.chars().skip(offset).collect()
}
fn ping_pong_offset(position: f32, max_offset: usize) -> usize {
    if max_offset == 0 {
        return 0;
    }
    let span = max_offset as f32;
    let cycle = span * 2.0;
    let position = position.max(0.0) % cycle;
    if position <= span {
        position.floor() as usize
    } else {
        (cycle - position).floor() as usize
    }
}
fn main_display_title(state: &WinampState) -> String {
    state
        .current_index
        .and_then(|index| state.playlist.get(index))
        .map(|track| track.display_title().to_string())
        .unwrap_or_else(|| state.status.clone())
}
/// Winamp's frames the analyzer runs between two refreshes of the player.
const VIS_FRAMES_PER_REFRESH: u32 = (VISUALIZER_REFRESH_MS as f32 / vis::FRAME_MS + 0.5) as u32;
/// What the visualizer paints in one frame, in its own pixels and `width` of
/// its columns: the field and its dots, then the bars or the wave on them.
fn vis_rects(
    runs: &[(usize, usize, usize, u8)],
    viscolor: &VisColor,
    background: [u8; 4],
    field: vis::Field,
    width: usize,
) -> Vec<(Rect, [u8; 4])> {
    let rect = |x: usize, y: usize, w: usize| Rect {
        x: x as f32,
        y: y as f32,
        width: w as f32,
        height: 1.0,
    };
    let mut out = vec![(
        Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: field.size().1 as f32,
        },
        background,
    )];
    if field.dotted() {
        let dots = viscolor.0[usize::from(vis::DOTS)];
        out.extend(
            vis::dots()
                .filter(|(x, _)| *x < width)
                .map(|(x, y)| (rect(x, y, 1), dots)),
        );
    }
    out.extend(
        runs.iter()
            .filter(|(x, ..)| *x < width)
            .map(|&(x, y, w, colour)| {
                (
                    rect(x, y, w.min(width - x)),
                    viscolor.0[usize::from(colour)],
                )
            }),
    );
    out
}
/// Winamp's visualizer at `origin`, the first `width` of its 76 columns
/// showing. It draws while there is a song, playing or paused, and not when
/// it is stopped or switched off: the skin's own art shows then. A click on
/// it, drawn or not, steps it on to the next mode.
#[composable]
fn ClassicVisualizer(
    state: MutableState<WinampState>,
    viscolor: VisColor,
    background: [u8; 4],
    origin: (f32, f32),
    field: vis::Field,
    width: usize,
    scale: f32,
) {
    let snapshot = state.get();
    let playing = snapshot.playback == PlaybackState::Playing;
    let mode = snapshot.vis_mode;
    let frame = cranpose_core::rememberMutableStateOf(Vec::<(usize, usize, usize, u8)>::new);
    cranpose_core::LaunchedEffect((playing, mode), async move |_scope| {
        if !playing || mode == vis::VisMode::Off {
            return;
        }
        let analyzer = RefCell::new(vis::Analyzer::default());
        cranpose_core::interval(Duration::from_millis(VISUALIZER_REFRESH_MS), move || {
            frame.set(match mode {
                vis::VisMode::Analyzer => {
                    let mut analyzer = analyzer.borrow_mut();
                    analyzer.advance(&audio::visualizer_bands(), VIS_FRAMES_PER_REFRESH);
                    analyzer.runs_in(field)
                }
                vis::VisMode::Oscilloscope => {
                    vis::oscilloscope_runs(&audio::visualizer_wave(), field)
                }
                vis::VisMode::Off => Vec::new(),
            });
        })
        .await;
    });
    let area = Modifier::empty()
        .size_points(
            scaled(width as f32, scale),
            scaled(field.size().1 as f32, scale),
        )
        .absolute_offset(scaled(origin.0, scale), scaled(origin.1, scale));
    if snapshot.playback != PlaybackState::Stopped && mode != vis::VisMode::Off {
        let rects = vis_rects(&frame.get(), &viscolor, background, field, width);
        Canvas(area.clone(), move |scope| {
            for (rect, colour) in &rects {
                scope.draw_rect_at(
                    Rect {
                        x: rect.x * scale,
                        y: rect.y * scale,
                        width: rect.width * scale,
                        height: rect.height * scale,
                    },
                    Brush::solid(color_from_rgba_u8(*colour)),
                );
            }
        });
    }
    Box(
        area.clickable(move |_| state.update(|s| s.vis_mode = s.vis_mode.next())),
        BoxSpec::default(),
        || {},
    );
}
fn color_from_rgba_u8(color: [u8; 4]) -> Color {
    Color::from_rgba_u8(color[0], color[1], color[2], color[3])
}
#[composable]
fn EqCurve(values: [f32; 11], atlas: ImageBitmap, scale: f32) {
    let bitmap = eq_graph::render(values, &atlas);
    let width = scaled(EQ_GRAPH_BG.2, scale);
    let height = scaled(EQ_GRAPH_BG.3, scale);
    cranpose_ui::Image(
        cranpose_ui::BitmapRegionPainter(
            bitmap.clone(),
            Rect {
                x: 0.,
                y: 0.,
                width: bitmap.width() as f32,
                height: bitmap.height() as f32,
            },
            cranpose_ui::ImageSampling::Nearest,
        ),
        None,
        Modifier::empty()
            .size_points(width, height)
            .absolute_offset(
                scaled(POS_EQ_GRAPH_BG.0, scale),
                scaled(POS_EQ_GRAPH_BG.1, scale),
            ),
        Alignment::TOP_START,
        cranpose_ui::ContentScale::FillBounds,
        1.0,
        None,
    );
}

#[composable]
fn Sprite(image: ImageBitmap, source: SpriteRect, x: f32, y: f32, scale: f32) {
    let bounds = pixel_grid::rect(x, y, source.2, source.3, scale);
    cranpose_ui::Image(
        cranpose_ui::BitmapRegionPainter(
            image,
            to_rect(source),
            cranpose_ui::ImageSampling::Nearest,
        ),
        None,
        Modifier::empty()
            .size_points(bounds.width, bounds.height)
            .absolute_offset(bounds.x, bounds.y),
        Alignment::TOP_START,
        cranpose_ui::ContentScale::FillBounds,
        1.0,
        None,
    );
}
#[composable]
fn TiledSprite(
    image: ImageBitmap,
    source: SpriteRect,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
) {
    for (cell, dx, dy) in native_sprite_tiles(source, width, height) {
        Sprite(image.clone(), cell, x + dx, y + dy, scale);
    }
}
fn button_semantics(
    label: String,
    on_click: Rc<dyn Fn()>,
) -> impl Fn(&mut cranpose_foundation::SemanticsConfiguration) {
    let action = cranpose_foundation::SemanticsCustomAction::new("", move || on_click());
    move |config| {
        config.role = Some(cranpose_foundation::SemanticsWidgetRole::Button);
        config.content_description = Some(label.clone());
        config.on_click = Some(action.clone());
    }
}

/// A button's artwork: the sheet and its released and pressed cells.
#[derive(Clone, PartialEq)]
struct ButtonSprites {
    image: ImageBitmap,
    normal: SpriteRect,
    pressed: SpriteRect,
}
#[composable]
fn PressableSprite(
    label: impl Into<String>,
    sprites: ButtonSprites,
    x: f32,
    y: f32,
    scale: f32,
    on_click: impl Fn() + 'static,
) {
    let hit_area = (x, y, sprites.normal.2, sprites.normal.3);
    PressableSpriteHitArea(
        label,
        sprites,
        PressableSpriteLayout {
            sprite_x: x,
            sprite_y: y,
            hit_area,
        },
        scale,
        on_click,
    );
}
#[composable]
fn PressableSpriteHitArea(
    label: impl Into<String>,
    sprites: ButtonSprites,
    layout: PressableSpriteLayout,
    scale: f32,
    on_click: impl Fn() + 'static,
) {
    let ButtonSprites {
        image,
        normal,
        pressed,
    } = sprites;
    let interaction_source = cranpose_ui::rememberMutableInteractionSource();
    let is_pressed = cranpose_ui::collect_is_pressed_as_state(&interaction_source);
    let on_click: Rc<dyn Fn()> = Rc::new(on_click);
    let semantics = button_semantics(label.into(), on_click.clone());
    let current = if is_pressed.get() { pressed } else { normal };
    let bounds = pixel_grid::rect(
        layout.sprite_x,
        layout.sprite_y,
        current.2,
        current.3,
        scale,
    );
    let hit_w = scaled(layout.hit_area.2, scale);
    let hit_h = scaled(layout.hit_area.3, scale);
    cranpose_ui::Image(
        cranpose_ui::BitmapRegionPainter(
            image,
            to_rect(current),
            cranpose_ui::ImageSampling::Nearest,
        ),
        None,
        Modifier::empty()
            .size_points(bounds.width, bounds.height)
            .absolute_offset(bounds.x, bounds.y),
        Alignment::TOP_START,
        cranpose_ui::ContentScale::FillBounds,
        1.0,
        None,
    );
    Box(
        Modifier::empty()
            .size_points(hit_w, hit_h)
            .absolute_offset(
                scaled(layout.hit_area.0, scale),
                scaled(layout.hit_area.1, scale),
            )
            .press_interaction_source(interaction_source)
            .stable_semantics(semantics)
            .focusable()
            .clickable(move |_| on_click()),
        BoxSpec::default(),
        || {},
    );
}
#[composable]
fn ClickTarget(
    label: impl Into<String>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    on_click: impl Fn() + 'static,
) {
    let on_click: Rc<dyn Fn()> = Rc::new(on_click);
    let semantics = button_semantics(label.into(), on_click.clone());
    let w = scaled(width, scale);
    let h = scaled(height, scale);
    Box(
        Modifier::empty()
            .size_points(w, h)
            .absolute_offset(scaled(x, scale), scaled(y, scale))
            .stable_semantics(semantics)
            .focusable()
            .clickable(move |_| on_click()),
        BoxSpec::default(),
        || {},
    );
}
#[composable]
pub fn PlaylistRowClickTarget(
    label: String,
    bounds: Rect,
    scale: f32,
    row_key: usize,
    on_click: impl Fn(Modifiers) + 'static,
) {
    let modifiers = cranpose_core::rememberMutableStateOf(|| Modifiers::NONE);
    let on_click = Rc::new(on_click);
    let activate = on_click.clone();
    let semantics = button_semantics(label, Rc::new(move || activate(Modifiers::NONE)));
    let w = scaled(bounds.width, scale);
    let h = scaled(bounds.height, scale);
    Box(
        Modifier::empty()
            .size_points(w, h)
            .absolute_offset(scaled(bounds.x, scale), scaled(bounds.y, scale))
            .stable_semantics(semantics)
            .focusable()
            .pointer_input(row_key, move |scope: PointerInputScope| async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        loop {
                            let event = await_scope.await_pointer_event().await;
                            modifiers.set(event.modifiers.unwrap_or(Modifiers::NONE));
                        }
                    })
                    .await;
            })
            .clickable(move |_| on_click(modifiers.get())),
        BoxSpec::default(),
        || {},
    );
}
fn player_slider_semantics(
    label: String,
    value: f32,
    on_change: Rc<dyn Fn(f32)>,
    on_drag_state: Rc<dyn Fn(bool)>,
) -> impl Fn(&mut cranpose_foundation::SemanticsConfiguration) {
    move |config| {
        config.content_description = Some(label.clone());
        config.state_description = Some(format!("{}%", (value * 100.0).round()));
        config.progress = Some(cranpose_ui::ProgressBarRangeInfo::new(value, 0.0, 1.0, 0));
        let change = on_change.clone();
        let drag = on_drag_state.clone();
        config.set_progress = Some(cranpose_ui::SemanticsSetProgress::new(move |next: f32| {
            drag(true);
            change(next.clamp(0.0, 1.0));
            drag(false);
            true
        }));
    }
}

#[composable]
fn DragSlider(
    label: impl Into<String>,
    area: ControlRect,
    value: f32,
    thumb_width: f32,
    on_change: impl Fn(f32) + 'static,
    on_drag_state: impl Fn(bool) + 'static,
) {
    let label = label.into();
    let on_change = Rc::new(on_change);
    let on_drag_state = Rc::new(on_drag_state);
    let dragging = cranpose_core::rememberMutableStateOf(|| false);
    let on_change_input = Rc::clone(&on_change);
    let on_drag_input = Rc::clone(&on_drag_state);
    cranpose_ui::Slider(
        Modifier::empty()
            .stable_semantics(player_slider_semantics(
                label,
                value,
                on_change.clone(),
                on_drag_state.clone(),
            ))
            .focusable()
            .size_points(area.scaled_width(), area.scaled_height())
            .absolute_offset(area.scaled_x(), area.scaled_y()),
        value,
        move |value| {
            if !dragging.get_non_reactive() {
                dragging.set(true);
                on_drag_input(true);
            }
            on_change_input(value);
        },
        move || {
            if dragging.get_non_reactive() {
                dragging.set(false);
                on_drag_state(false);
            }
        },
        cranpose_ui::SliderSpec::new().thumb_extent(scaled(thumb_width, area.scale)),
        |_| {},
    );
}
#[composable]
fn VerticalDragSlider(
    label: impl Into<String>,
    area: ControlRect,
    value: f32,
    thumb_extent: f32,
    invert: bool,
    on_change: impl Fn(f32) + 'static,
    on_drag_state: impl Fn(bool) + 'static,
) {
    let label = label.into();
    let on_change = Rc::new(on_change);
    let on_drag_state = Rc::new(on_drag_state);
    let dragging = cranpose_core::rememberMutableStateOf(|| false);
    let on_change_input = Rc::clone(&on_change);
    let on_drag_input = Rc::clone(&on_drag_state);
    cranpose_ui::Slider(
        Modifier::empty()
            .stable_semantics(player_slider_semantics(
                label,
                value,
                on_change.clone(),
                on_drag_state.clone(),
            ))
            .focusable()
            .size_points(area.scaled_width(), area.scaled_height())
            .absolute_offset(area.scaled_x(), area.scaled_y()),
        value,
        move |value| {
            if !dragging.get_non_reactive() {
                dragging.set(true);
                on_drag_input(true);
            }
            on_change_input(value);
        },
        move || {
            if dragging.get_non_reactive() {
                dragging.set(false);
                on_drag_state(false);
            }
        },
        cranpose_ui::SliderSpec::new()
            .thumb_extent(scaled(thumb_extent, area.scale))
            .orientation(cranpose_ui::SliderOrientation::Vertical)
            .reverse_direction(invert),
        |_| {},
    );
}
/// The main window's cursor regions, listed from the window itself down to
/// the controls that override it.
///
/// Order matters: a region that contains another is listed first, because the
/// framework hands the cursor to the topmost hit region and later siblings sit
/// on top. `main_window_cursor_areas_run_general_to_specific` is the guard.
fn main_window_cursor_areas() -> [(SkinCursor, SpriteRect); 10] {
    [
        (SkinCursor::MainWindow, MAIN_WINDOW),
        (SkinCursor::MainTitleBar, TITLE_DRAG_AREA),
        (
            SkinCursor::MainMenu,
            button_area(POS_OPTIONS_BUTTON, MAIN_OPTIONS_BUTTON),
        ),
        (
            SkinCursor::MainMinimize,
            button_area(POS_MINIMIZE_BUTTON, MAIN_MINIMIZE_BUTTON),
        ),
        (
            SkinCursor::MainWindowshade,
            button_area(POS_SHADE_BUTTON, MAIN_SHADE_BUTTON),
        ),
        (
            SkinCursor::MainClose,
            button_area(POS_CLOSE_BUTTON, MAIN_CLOSE_BUTTON),
        ),
        (
            SkinCursor::SongName,
            (
                POS_MAIN_TRACK_TEXT.0,
                POS_MAIN_TRACK_TEXT.1,
                MAIN_TRACK_TEXT_WIDTH,
                WINAMP_SYSTEM_LINE_HEIGHT,
            ),
        ),
        (
            SkinCursor::PositionBar,
            (POS_POSBAR.0, POS_POSBAR.1, POSBAR_BG.2, POSBAR_BG.3),
        ),
        (
            SkinCursor::VolumeBalance,
            (
                POS_VOLUME.0,
                POS_VOLUME.1,
                VOLUME_BG_WIDTH,
                VOLUME_BG_HEIGHT,
            ),
        ),
        (
            SkinCursor::VolumeBalance,
            (
                POS_BALANCE.0,
                POS_BALANCE.1,
                BALANCE_BG_WIDTH,
                BALANCE_BG_HEIGHT,
            ),
        ),
    ]
}

/// The rolled-up main window's cursor regions: the strip, then the buttons
/// and the small seek bar on it.
fn shade_cursor_areas() -> [(SkinCursor, SpriteRect); 6] {
    [
        (
            SkinCursor::ShadeWindow,
            (0.0, 0.0, MAIN_WIDTH, MAIN_SHADE_HEIGHT),
        ),
        (
            SkinCursor::MainMenu,
            button_area(POS_OPTIONS_BUTTON, MAIN_OPTIONS_BUTTON),
        ),
        (
            SkinCursor::ShadeMinimize,
            button_area(POS_MINIMIZE_BUTTON, MAIN_MINIMIZE_BUTTON),
        ),
        (
            SkinCursor::ShadeWindowshade,
            button_area(POS_SHADE_BUTTON, MAIN_UNSHADE_BUTTON),
        ),
        (
            SkinCursor::ShadeClose,
            button_area(POS_CLOSE_BUTTON, MAIN_CLOSE_BUTTON),
        ),
        (
            SkinCursor::ShadePositionBar,
            button_area(POS_SHADE_POSBAR, SHADE_POSBAR_BG),
        ),
    ]
}

/// The equalizer's cursor regions: the window, its title bar, its close button
/// and every band slider, in that order.
fn equalizer_cursor_areas() -> Vec<(SkinCursor, SpriteRect)> {
    let mut areas = vec![
        (SkinCursor::EqualizerWindow, EQ_WINDOW),
        (SkinCursor::EqualizerTitleBar, EQ_DRAG_AREA),
        (
            SkinCursor::EqualizerClose,
            button_area(POS_EQ_CLOSE_BUTTON, EQ_CLOSE_BUTTON),
        ),
    ];
    areas.extend(EQ_SLIDER_XS.map(|slider_x| {
        (
            SkinCursor::EqualizerSlider,
            (
                slider_x,
                EQ_SLIDER_BG_Y,
                EQ_SLIDER_BG.2,
                EQ_SLIDER_TRACK_HEIGHT,
            ),
        )
    }));
    areas
}

/// The playlist's cursor regions. Its window grows with the handle at its
/// corner, so every rectangle is measured against the current size rather than
/// the classic one.
/// Where the playlist's close button sits for a window of `width`.
fn playlist_close_button_area(width: f32) -> SpriteRect {
    (
        width - PLAYLIST_CLOSE_BUTTON_INSET,
        PLAYLIST_CLOSE_BUTTON.1,
        PLAYLIST_CLOSE_BUTTON.2,
        PLAYLIST_CLOSE_BUTTON.3,
    )
}
fn playlist_cursor_areas(layout: PlaylistCursorLayout) -> [(SkinCursor, SpriteRect); 5] {
    [
        (
            SkinCursor::PlaylistWindow,
            (0.0, 0.0, layout.width, layout.height),
        ),
        (
            SkinCursor::PlaylistTitleBar,
            (0.0, 0.0, layout.width, PLAYLIST_DRAG_AREA.3),
        ),
        (
            SkinCursor::PlaylistClose,
            playlist_close_button_area(layout.width),
        ),
        (
            SkinCursor::PlaylistScrollBar,
            (
                layout.scroll_track_x - PLAYLIST_SCROLL_HIT_PAD_X,
                PLAYLIST_LIST_BG.1,
                PLAYLIST_SCROLL_TRACK.2 + PLAYLIST_SCROLL_HIT_PAD_X * 2.0,
                layout.list_height,
            ),
        ),
        (
            SkinCursor::PlaylistResize,
            (
                layout.width - PLAYLIST_RESIZE_HANDLE,
                layout.height - PLAYLIST_RESIZE_HANDLE,
                PLAYLIST_RESIZE_HANDLE,
                PLAYLIST_RESIZE_HANDLE,
            ),
        ),
    ]
}

/// The playlist measurements its cursor regions are cut from.
#[derive(Clone, Copy, PartialEq)]
struct PlaylistCursorLayout {
    width: f32,
    height: f32,
    list_height: f32,
    scroll_track_x: f32,
}

/// Emits one cursor region per entry the skin has a cursor for.
#[composable]
fn CursorRegions(cursors: cursors::SkinCursors, areas: Vec<(SkinCursor, SpriteRect)>, scale: f32) {
    if cursors.is_empty() {
        return;
    }
    for (region, area) in areas {
        CursorRegion(cursors.get(region), area, scale);
    }
}

/// The rectangle a title-bar button occupies: where it is drawn, at the size
/// of its sprite.
fn button_area(position: (f32, f32), sprite: SpriteRect) -> SpriteRect {
    (position.0, position.1, sprite.2, sprite.3)
}

/// Declares the pointer's appearance over one rectangle of a skin window.
///
/// The region draws nothing; it exists so the framework has somewhere to hang
/// a cursor. Regions are emitted from the general to the specific — the whole
/// window first, then the title bar, then the buttons on it — because the
/// topmost hit region under the pointer is the one that decides, and later
/// siblings sit on top. The controls themselves name no cursor, so they let
/// the region beneath them answer.
///
/// A skin that names no cursor for this region emits nothing at all, which is
/// what leaves the Catamp skins on the platform's own arrow.
#[composable]
fn CursorRegion(cursor: Option<PointerIcon>, area: SpriteRect, scale: f32) {
    if let Some(cursor) = cursor {
        let bounds = pixel_grid::rect(area.0, area.1, area.2, area.3, scale);
        Box(
            Modifier::empty()
                .size_points(bounds.width, bounds.height)
                .absolute_offset(bounds.x, bounds.y)
                .pointer_icon(cursor),
            BoxSpec::default(),
            || {},
        );
    }
}
#[composable]
fn WindowDragHandle(drag_target: WinampDragTarget, area: SpriteRect, scale: f32) {
    let modifier = Modifier::empty()
        .size_points(scaled(area.2, scale), scaled(area.3, scale))
        .absolute_offset(scaled(area.0, scale), scaled(area.1, scale));
    match drag_target {
        WinampDragTarget::Native => {
            Box(
                modifier.window_drag_area(|| {}, || {}),
                BoxSpec::default(),
                || {},
            );
        }
        WinampDragTarget::Dockable {
            pane,
            dock,
            main_window,
            state: pane_window,
            dock_slots,
        } => {
            Box(
                modifier.window_drag_area(
                    || {},
                    move || {
                        dock_a_pane_let_go_on_the_stack(
                            pane,
                            pane_window,
                            main_window,
                            dock_slots,
                            dock,
                        );
                    },
                ),
                BoxSpec::default(),
                || {},
            );
        }
        #[cfg(target_os = "android")]
        WinampDragTarget::AndroidHost {
            host_window,
            overlay_position,
            ..
        } => {
            let drag_origin = cranpose_core::rememberMutableStateOf(|| None::<(Point, Point)>);
            let drag_active = cranpose_core::rememberMutableStateOf(|| false);
            Box(
                modifier.pointer_input((), {
                    move |scope: PointerInputScope| async move {
                        scope
                            .await_pointer_event_scope(|await_scope| async move {
                                loop {
                                    let event = await_scope.await_pointer_event().await;
                                    let pointer_screen =
                                        android_pointer_screen_position(event.global_position);
                                    match event.kind {
                                        PointerEventKind::Down => {
                                            drag_origin.set(Some((
                                                pointer_screen,
                                                overlay_position.get_non_reactive(),
                                            )));
                                            drag_active.set(false);
                                            event.consume();
                                        }
                                        PointerEventKind::Move => {
                                            if !event.buttons.contains(PointerButton::Primary) {
                                                drag_origin.set(None);
                                                drag_active.set(false);
                                                continue;
                                            }
                                            if let Some((pointer_start, window_start)) =
                                                drag_origin.get()
                                            {
                                                let dx = pointer_screen.x - pointer_start.x;
                                                let dy = pointer_screen.y - pointer_start.y;
                                                let threshold = scaled(3.0, scale).max(3.0);
                                                if drag_active.get()
                                                    || dx * dx + dy * dy >= threshold * threshold
                                                {
                                                    let next = Point::new(
                                                        snap_to_pixel(window_start.x + dx),
                                                        snap_to_pixel(window_start.y + dy),
                                                    );
                                                    overlay_position.set(next);
                                                    set_android_winamp_surface_origin(next);
                                                    let _ = host_window.set_position(next);
                                                    drag_active.set(true);
                                                    event.consume();
                                                }
                                            }
                                        }
                                        PointerEventKind::Up | PointerEventKind::Cancel => {
                                            drag_origin.set(None);
                                            drag_active.set(false);
                                        }
                                        PointerEventKind::Scroll
                                        | PointerEventKind::RotaryScrollPre
                                        | PointerEventKind::RotaryScroll
                                        | PointerEventKind::Zoom
                                        | PointerEventKind::ButtonDown(_)
                                        | PointerEventKind::ButtonUp(_)
                                        | PointerEventKind::Enter
                                        | PointerEventKind::Exit => {}
                                    }
                                }
                            })
                            .await;
                    }
                }),
                BoxSpec::default(),
                || {},
            );
        }
        WinampDragTarget::Tearable {
            pane,
            dock,
            offset,
            main_window,
            state: pane_window,
        } => {
            let pressed_at = cranpose_core::rememberMutableStateOf(|| None::<Point>);
            Box(
                modifier.pointer_input(
                    (scale.to_bits(), offset.x.to_bits(), offset.y.to_bits()),
                    {
                        move |scope: PointerInputScope| async move {
                            scope
                                .await_pointer_event_scope(|await_scope| async move {
                                    loop {
                                        let event = await_scope.await_pointer_event().await;
                                        match event.kind {
                                            PointerEventKind::Down => {
                                                pressed_at.set(Some(event.global_position));
                                                event.consume();
                                            }
                                            PointerEventKind::Move => {
                                                let Some(start) = pressed_at.get() else {
                                                    continue;
                                                };
                                                let travel = Point::new(
                                                    event.global_position.x - start.x,
                                                    event.global_position.y - start.y,
                                                );
                                                if pane_left_the_stack(travel) {
                                                    pressed_at.set(None);
                                                    let home = main_window
                                                        .position_non_reactive()
                                                        .unwrap_or(Point::new(0.0, 0.0));
                                                    pane_window.set_position(Some(Point::new(
                                                        snap_to_pixel(
                                                            home.x
                                                                + scaled(offset.x, scale)
                                                                + travel.x,
                                                        ),
                                                        snap_to_pixel(
                                                            home.y
                                                                + scaled(offset.y, scale)
                                                                + travel.y,
                                                        ),
                                                    )));
                                                    dock.update(|held| held.tear(pane));
                                                }
                                            }
                                            PointerEventKind::Up | PointerEventKind::Cancel => {
                                                pressed_at.set(None);
                                            }
                                            _ => {}
                                        }
                                    }
                                })
                                .await;
                        }
                    },
                ),
                BoxSpec::default(),
                || {},
            );
        }
        WinampDragTarget::Fixed(_) => {
            Box(modifier, BoxSpec::default(), || {});
        }
        WinampDragTarget::Inline(drag) => {
            let session = cranpose_core::rememberMutableStateOf(|| None::<InlineDragSession>);
            Box(
                modifier.pointer_input((), {
                    move |scope: PointerInputScope| async move {
                        scope
                            .await_pointer_event_scope(|await_scope| async move {
                                loop {
                                    let event = await_scope.await_pointer_event().await;
                                    match event.kind {
                                        PointerEventKind::Down => {
                                            session.set(Some(drag.press(event.global_position)));
                                            event.consume();
                                        }
                                        PointerEventKind::Move => {
                                            if !event.buttons.contains(PointerButton::Primary) {
                                                session.set(None);
                                                continue;
                                            }
                                            if let Some(held) = session.get() {
                                                drag.carry(&held, event.global_position);
                                                event.consume();
                                            }
                                        }
                                        PointerEventKind::Up | PointerEventKind::Cancel => {
                                            if session.get().is_some() {
                                                drag.windows.save();
                                            }
                                            session.set(None);
                                        }
                                        PointerEventKind::Scroll
                                        | PointerEventKind::RotaryScrollPre
                                        | PointerEventKind::RotaryScroll
                                        | PointerEventKind::Zoom
                                        | PointerEventKind::ButtonDown(_)
                                        | PointerEventKind::ButtonUp(_)
                                        | PointerEventKind::Enter
                                        | PointerEventKind::Exit => {}
                                    }
                                }
                            })
                            .await;
                    }
                }),
                BoxSpec::default(),
                || {},
            );
        }
    }
}
/// Where the playlist's corner reads and writes the playlist's size, in skin
/// pixels: the canvas's layout in a browser, the window state on a desktop.
#[derive(Clone, Copy, PartialEq)]
enum PlaylistSizeSource {
    Inline(WinampInlineWindowStates),
    Window {
        state: WindowState,
        scale: f32,
    },
    Stack {
        windows: WinampPeerWindowStates,
        base_scale: f32,
        above: f32,
        side_margin: f32,
    },
}
impl PlaylistSizeSource {
    fn of(drag_target: WinampDragTarget, scale: f32) -> Option<Self> {
        match drag_target {
            WinampDragTarget::Inline(drag) => Some(Self::Inline(drag.windows)),
            WinampDragTarget::Tearable { state, .. } | WinampDragTarget::Dockable { state, .. } => {
                Some(Self::Window { state, scale })
            }
            _ => None,
        }
    }
    fn get(self) -> Size {
        match self {
            Self::Inline(windows) => windows.playlist_size.get_non_reactive(),
            Self::Window { state, scale } => {
                let size = state.size_non_reactive();
                Size::new(size.width / scale, size.height / scale)
            }
            Self::Stack { windows, .. } => windows.stack.get_non_reactive(),
        }
    }
    fn set(self, size: Size) {
        match self {
            Self::Inline(windows) => windows.playlist_size.set(size),
            Self::Window { state, scale } => {
                state.set_size(Size::new(size.width * scale, size.height * scale))
            }
            Self::Stack { windows, .. } => windows.stack.set(size),
        }
    }
    fn stretched(self, held: Size, travel: Point, scale: f32) -> Size {
        match self {
            Self::Stack {
                base_scale,
                above,
                side_margin,
                ..
            } => stack_size::stretched(held, travel, base_scale, above, side_margin),
            _ => playlist_size::stretched(held, Point::new(travel.x / scale, travel.y / scale)),
        }
    }
    /// The browser keeps its layout itself; a desktop window's size is kept
    /// with the window's place.
    fn keep(self) {
        if let Self::Inline(windows) = self {
            windows.save();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Self::Stack { windows, .. } = self {
            save_window_config_background(SavedWinampWindowConfig::from_states(windows));
        }
    }
}
/// The playlist's corner resizes a detached playlist in classic tile steps.
/// In a desktop stack it changes the shared zoom and the playlist's height.
/// The gesture keeps the scale from its press so a growing handle cannot
/// change the conversion of pointer movement halfway through a drag.
#[composable]
fn PlaylistResizeHandle(source: Option<PlaylistSizeSource>, area: SpriteRect, scale: f32) {
    let Some(source) = source else {
        return;
    };
    let current = cranpose_core::rememberUpdatedState((source, scale));
    let grabbed =
        cranpose_core::rememberMutableStateOf(|| None::<(Point, Size, PlaylistSizeSource, f32)>);
    Box(
        Modifier::empty()
            .size_points(scaled(area.2, scale), scaled(area.3, scale))
            .absolute_offset(scaled(area.0, scale), scaled(area.1, scale))
            .pointer_input((), move |scope: PointerInputScope| async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        loop {
                            let event = await_scope.await_pointer_event().await;
                            match event.kind {
                                PointerEventKind::Down => {
                                    let (source, scale) = current.get();
                                    grabbed.set(Some((
                                        event.global_position,
                                        source.get(),
                                        source,
                                        scale,
                                    )));
                                    event.consume();
                                }
                                PointerEventKind::Move => {
                                    let Some((grabbed_at, held, source, held_scale)) =
                                        grabbed.get()
                                    else {
                                        continue;
                                    };
                                    let size = source.stretched(
                                        held,
                                        Point::new(
                                            event.global_position.x - grabbed_at.x,
                                            event.global_position.y - grabbed_at.y,
                                        ),
                                        held_scale,
                                    );
                                    if size != source.get() {
                                        source.set(size);
                                    }
                                    event.consume();
                                }
                                PointerEventKind::Up | PointerEventKind::Cancel => {
                                    if let Some((_, _, source, _)) = grabbed.get() {
                                        grabbed.set(None);
                                        source.keep();
                                    }
                                }
                                _ => {}
                            }
                        }
                    })
                    .await;
            }),
        BoxSpec::default(),
        || {},
    );
}
#[composable]
fn TransportButtons(cbuttons: ImageBitmap, state: MutableState<WinampState>, scale: f32) {
    #[cfg(not(target_arch = "wasm32"))]
    if mobile::touch_controls_enabled() {
        mobile::TouchTransport(cbuttons, state, scale);
        return;
    }
    {
        let state_click = state;
        PressableSprite(
            "Previous track",
            ButtonSprites {
                image: cbuttons.clone(),
                normal: PREV_BUTTON,
                pressed: PREV_BUTTON_ACTIVE,
            },
            POS_CBUTTONS.0,
            POS_CBUTTONS.1,
            scale,
            move || {
                previous_track(state_click);
            },
        );
    }
    {
        let state_click = state;
        PressableSprite(
            "Play",
            ButtonSprites {
                image: cbuttons.clone(),
                normal: PLAY_BUTTON,
                pressed: PLAY_BUTTON_ACTIVE,
            },
            POS_CBUTTONS.0 + 23.0,
            POS_CBUTTONS.1,
            scale,
            move || {
                play_or_resume(state_click);
            },
        );
    }
    {
        let state_click = state;
        PressableSprite(
            "Pause",
            ButtonSprites {
                image: cbuttons.clone(),
                normal: PAUSE_BUTTON,
                pressed: PAUSE_BUTTON_ACTIVE,
            },
            POS_CBUTTONS.0 + 46.0,
            POS_CBUTTONS.1,
            scale,
            move || {
                pause_playback(state_click);
            },
        );
    }
    {
        let state_click = state;
        PressableSprite(
            "Stop",
            ButtonSprites {
                image: cbuttons.clone(),
                normal: STOP_BUTTON,
                pressed: STOP_BUTTON_ACTIVE,
            },
            POS_CBUTTONS.0 + 69.0,
            POS_CBUTTONS.1,
            scale,
            move || {
                stop_playback(state_click);
            },
        );
    }
    {
        let state_click = state;
        PressableSprite(
            "Next track",
            ButtonSprites {
                image: cbuttons.clone(),
                normal: NEXT_BUTTON,
                pressed: NEXT_BUTTON_ACTIVE,
            },
            POS_CBUTTONS.0 + 92.0,
            POS_CBUTTONS.1,
            scale,
            move || {
                next_track(state_click);
            },
        );
    }
    {
        let state_click = state;
        PressableSprite(
            "Open audio files",
            ButtonSprites {
                image: cbuttons,
                normal: EJECT_BUTTON,
                pressed: EJECT_BUTTON_ACTIVE,
            },
            POS_EJECT.0,
            POS_EJECT.1,
            scale,
            move || {
                open_audio_files(state_click);
            },
        );
    }
}
fn apply_loaded_skin(
    state: MutableState<WinampState>,
    skin_state: WinampSkinState,
    bytes: &[u8],
    label: &str,
    skin_path: Option<String>,
) {
    match load_skin(bytes) {
        Ok(skin) => {
            skin_state.set(Ok(skin));
            state.update(|s| {
                s.skin_path = skin_path.clone();
                s.status = if label.is_empty() {
                    "Loaded Skin".to_string()
                } else {
                    format!("Loaded Skin {label}")
                };
            });
        }
        Err(error) => {
            state.update(|s| s.status = format!("Skin Load Failed: {error:#}"));
        }
    }
}
fn open_skin_file(state: MutableState<WinampState>, _skin_state: WinampSkinState) {
    state.update(|s| {
        s.pending_skin_pick = true;
        s.status = "Opening skin picker".to_string();
    });
}
fn open_audio_files(state: MutableState<WinampState>) {
    request_pick(state, false, false);
}
fn request_pick(state: MutableState<WinampState>, folder: bool, append: bool) {
    let pick = PendingPick { folder, append };
    state.update(|s| {
        s.folder_scan_revision = s.folder_scan_revision.wrapping_add(1);
        s.folder_autoplay = None;
        s.pending_pick = Some(pick);
        s.status = if folder {
            "Opening folder picker"
        } else {
            "Opening file picker"
        }
        .to_string();
    });
}
fn add_audio_files(state: MutableState<WinampState>) {
    request_pick(state, false, true);
}
fn add_audio_folder(state: MutableState<WinampState>) {
    request_pick(state, true, true);
}
fn replace_playlist_and_play(state: MutableState<WinampState>, tracks: Vec<Track>) {
    if tracks.is_empty() {
        state.update(|s| {
            s.status = "No Supported Audio".to_string();
        });
        return;
    }
    state.update(|s| {
        replace_playlist_tracks(s, tracks);
    });
    start_track(state, 0);
}
fn append_playlist_and_play(state: MutableState<WinampState>, tracks: Vec<Track>) {
    if tracks.is_empty() {
        state.update(|s| {
            s.status = "No Supported Audio".to_string();
        });
        return;
    }
    let first_added = state.get_non_reactive().playlist.len();
    let should_start = state.get_non_reactive().playback == PlaybackState::Stopped;
    state.update(|s| {
        append_playlist_tracks(s, tracks);
    });
    if should_start {
        start_track(state, first_added);
    }
}
fn replace_playlist_tracks(state: &mut WinampState, tracks: Vec<Track>) {
    set_playlist_tracks(state, tracks);
    state.current_index = Some(0);
    set_playlist_selection(state, [0]);
    state.playlist_scroll = 0.0;
    state.position = 0.0;
    state.elapsed_seconds = 0.0;
    state.duration_seconds = None;
    state.title_marquee_phase = 0.0;
    state.status = format!("Loaded {} Track(s)", state.playlist.len());
    refresh_shuffle_order(state);
}
#[cfg(any(
    not(target_arch = "wasm32"),
    all(feature = "web", target_arch = "wasm32"),
    test
))]
fn append_playlist_tracks(state: &mut WinampState, tracks: Vec<Track>) -> bool {
    let was_empty = state.playlist.is_empty();
    let added_count = tracks.len();
    playlist_tracks_mut(state).extend(tracks);
    if was_empty {
        state.current_index = Some(0);
        set_playlist_selection(state, [0]);
        state.playlist_scroll = 0.0;
        state.position = 0.0;
        state.elapsed_seconds = 0.0;
        state.duration_seconds = None;
        state.title_marquee_phase = 0.0;
        state.status = format!("Loaded {} Track(s)", state.playlist.len());
    } else {
        normalize_playlist_selection(state);
        state.status = format!("Added {added_count} Track(s)");
    }
    refresh_shuffle_order(state);
    was_empty
}
fn set_playlist_selection<I>(state: &mut WinampState, indices: I)
where
    I: IntoIterator<Item = usize>,
{
    state.selected_indices = indices.into_iter().collect();
    normalize_playlist_selection(state);
    state.selection_anchor = state.selected_indices.last().copied();
}
fn normalize_playlist_selection(state: &mut WinampState) {
    state.selected_indices.sort_unstable();
    state.selected_indices.dedup();
    let len = state.playlist.len();
    state.selected_indices.retain(|index| *index < len);
    if state
        .selection_anchor
        .is_some_and(|anchor| anchor >= state.playlist.len())
    {
        state.selection_anchor = state.selected_indices.last().copied();
    }
}
fn selected_playlist_indices_or_current(state: &WinampState) -> Vec<usize> {
    let mut indices = state
        .selected_indices
        .iter()
        .copied()
        .filter(|index| *index < state.playlist.len())
        .collect::<Vec<_>>();
    if indices.is_empty() {
        if let Some(index) = state
            .current_index
            .filter(|index| *index < state.playlist.len())
        {
            indices.push(index);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    indices
}
fn remove_all_tracks(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    if snapshot.playlist.is_empty() {
        state.update(|s| s.status = "Playlist Empty".to_string());
        return;
    }
    if snapshot.playback != PlaybackState::Stopped {
        let _ = audio::stop();
    }
    state.update(|s| {
        clear_playlist_state(s);
    });
}
fn clear_playlist_state(state: &mut WinampState) {
    set_playlist_tracks(state, Vec::new());
    state.current_index = None;
    state.selected_indices.clear();
    state.selection_anchor = None;
    state.shuffle_order.clear();
    state.playlist_scroll = 0.0;
    state.playback = PlaybackState::Stopped;
    state.position = 0.0;
    state.elapsed_seconds = 0.0;
    state.duration_seconds = None;
    state.title_marquee_phase = 0.0;
    state.status = "Playlist Empty".to_string();
}
fn remove_selected_tracks(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    let indices = selected_playlist_indices_or_current(&snapshot);
    remove_playlist_indices_action(state, indices);
}
fn remove_unselected_tracks(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    let selected = selected_playlist_indices_or_current(&snapshot)
        .into_iter()
        .collect::<HashSet<_>>();
    let indices = snapshot
        .playlist
        .iter()
        .enumerate()
        .filter_map(|(index, _)| (!selected.contains(&index)).then_some(index))
        .collect::<Vec<_>>();
    remove_playlist_indices_action(state, indices);
}
fn remove_duplicate_tracks(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    let indices = duplicate_playlist_indices(snapshot.playlist.as_slice());
    remove_playlist_indices_action(state, indices);
}
fn duplicate_playlist_indices(playlist: &[Track]) -> Vec<usize> {
    let mut seen = HashSet::new();
    let mut indices = Vec::new();
    for (index, track) in playlist.iter().enumerate() {
        if !seen.insert(duplicate_track_key(track)) {
            indices.push(index);
        }
    }
    indices
}
fn duplicate_track_key(track: &Track) -> String {
    track
        .path
        .as_deref()
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| track.display_title())
        .to_ascii_lowercase()
}
fn remove_playlist_indices_action(state: MutableState<WinampState>, indices: Vec<usize>) {
    let snapshot = state.get_non_reactive();
    if snapshot.playlist.is_empty() {
        state.update(|s| s.status = "Playlist Empty".to_string());
        return;
    }
    if indices.is_empty() {
        state.update(|s| s.status = "No Tracks Removed".to_string());
        return;
    }
    if snapshot
        .current_index
        .is_some_and(|current| indices.contains(&current))
        && snapshot.playback != PlaybackState::Stopped
    {
        let _ = audio::stop();
    }
    state.update(|s| {
        let removed = remove_playlist_indices(s, &indices);
        if removed > 0 && !s.playlist.is_empty() {
            s.status = format!("Removed {removed} Track(s)");
        }
    });
}
fn remove_playlist_indices(state: &mut WinampState, indices: &[usize]) -> usize {
    let len = state.playlist.len();
    if len == 0 {
        clear_playlist_state(state);
        return 0;
    }
    let mut remove = vec![false; len];
    for index in indices.iter().copied().filter(|index| *index < len) {
        remove[index] = true;
    }
    let removed_count = remove.iter().filter(|remove| **remove).count();
    if removed_count == 0 {
        return 0;
    }
    let old_current = state.current_index.filter(|index| *index < len);
    let removed_current = old_current.is_some_and(|index| remove[index]);
    let old_selected = state.selected_indices.clone();
    let old_playlist = Rc::clone(&state.playlist);
    let mut old_to_new = vec![None; len];
    let mut new_playlist = Vec::with_capacity(len - removed_count);
    for (old_index, track) in old_playlist.iter().cloned().enumerate() {
        if remove[old_index] {
            continue;
        }
        old_to_new[old_index] = Some(new_playlist.len());
        new_playlist.push(track);
    }
    set_playlist_tracks(state, new_playlist);
    if state.playlist.is_empty() {
        clear_playlist_state(state);
        return removed_count;
    }
    state.current_index = old_current
        .and_then(|index| old_to_new[index])
        .or_else(|| nearest_surviving_playlist_index(old_current.unwrap_or(0), &old_to_new))
        .or(Some(0));
    if removed_current {
        state.playback = PlaybackState::Stopped;
        state.position = 0.0;
        state.elapsed_seconds = 0.0;
        state.duration_seconds = None;
        state.title_marquee_phase = 0.0;
    }
    state.selected_indices = old_selected
        .into_iter()
        .filter_map(|index| old_to_new.get(index).copied().flatten())
        .collect();
    normalize_playlist_selection(state);
    if state.selected_indices.is_empty() {
        if let Some(current) = state.current_index {
            set_playlist_selection(state, [current]);
        }
    }
    if let Some(current) = state.current_index {
        scroll_playlist_to_track(state, current);
    }
    refresh_shuffle_order(state);
    removed_count
}
fn nearest_surviving_playlist_index(
    old_index: usize,
    old_to_new: &[Option<usize>],
) -> Option<usize> {
    old_to_new
        .iter()
        .skip(old_index)
        .find_map(|index| *index)
        .or_else(|| {
            old_to_new
                .iter()
                .take(old_index)
                .rev()
                .find_map(|index| *index)
        })
}
fn select_no_tracks(state: MutableState<WinampState>) {
    state.update(|s| {
        s.selected_indices.clear();
        s.selection_anchor = None;
        s.status = "Selection Cleared".to_string();
    });
}
fn select_all_tracks(state: MutableState<WinampState>) {
    state.update(|s| {
        let len = s.playlist.len();
        set_playlist_selection(s, 0..len);
        s.status = format!("Selected {} Track(s)", s.selected_indices.len());
    });
}
fn invert_track_selection(state: MutableState<WinampState>) {
    state.update(|s| {
        let selected = s.selected_indices.iter().copied().collect::<HashSet<_>>();
        let inverted = (0..s.playlist.len())
            .filter(|index| !selected.contains(index))
            .collect::<Vec<_>>();
        set_playlist_selection(s, inverted);
        s.status = format!("Selected {} Track(s)", s.selected_indices.len());
    });
}
fn select_search_matches(state: MutableState<WinampState>) {
    state.update(|s| {
        if !s.playlist_search_visible {
            s.playlist_search_query = playlist_search_query(s).unwrap_or_default();
            s.playlist_search_revision = s.playlist_search_revision.wrapping_add(1);
        }
        s.playlist_search_visible = true;
        let query = s.playlist_search_query.clone();
        apply_playlist_search_filter_in_state(s, &query);
        s.status = format!("Selected {} Match(es)", s.selected_indices.len());
    });
}
fn apply_playlist_search_filter_in_state(state: &mut WinampState, query: &str) {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        state.selected_indices.clear();
        state.selection_anchor = None;
        return;
    }
    let matches = state
        .playlist
        .iter()
        .enumerate()
        .filter_map(|(index, track)| {
            let title = track.display_title().to_ascii_lowercase();
            let path = track.path.as_deref().unwrap_or("").to_ascii_lowercase();
            (title.contains(&query) || path.contains(&query)).then_some(index)
        })
        .collect::<Vec<_>>();
    set_playlist_selection(state, matches);
}
fn set_text_field_text(field: &TextFieldState, text: &str) {
    if field.text() == text {
        return;
    }
    field.edit(|buffer| {
        let len = buffer.text().len();
        buffer.replace(TextRange::new(0, len), text);
        buffer.place_cursor_at_end();
    });
}
fn playlist_search_query(state: &WinampState) -> Option<String> {
    let index = state
        .selection_anchor
        .or(state.current_index)
        .filter(|index| *index < state.playlist.len())?;
    let title = state.playlist[index].display_title();
    let artist = parsed_track_artist(title);
    let query = artist.filter(|artist| artist.len() >= 2).unwrap_or(title);
    let query = query.trim();
    (!query.is_empty()).then(|| query.to_string())
}
fn sort_playlist_by_title(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Title) {}
        },
    );
}
fn sort_playlist_by_artist(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Artist) {}
        },
    );
}
fn sort_playlist_by_file_name(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::FileName) {}
        },
    );
}
fn sort_playlist_by_path(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Path) {}
        },
    );
}
fn sort_playlist_by_extension(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Extension) {}
        },
    );
}
fn sort_playlist_by_duration(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Duration) {}
        },
    );
}
fn sort_playlist_by_genre(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Genre) {}
        },
    );
}
fn sort_playlist_by_tag(state: MutableState<WinampState>) {
    state.update(
        |s| {
            if sort_playlist_tracks_by_field(s, PlaylistSortField::Tag) {}
        },
    );
}
#[derive(Clone, Copy)]
enum PlaylistSortField {
    Title,
    Artist,
    FileName,
    Path,
    Extension,
    Genre,
    Duration,
    Tag,
}
fn sort_playlist_tracks_by_field(state: &mut WinampState, field: PlaylistSortField) -> bool {
    if state.playlist.len() < 2 {
        state.status = "Playlist Sorted".to_string();
        return false;
    }
    let mut indexed: Vec<_> = std::mem::take(playlist_tracks_mut(state))
        .into_iter()
        .enumerate()
        .collect();
    indexed.sort_by(|(_, left), (_, right)| {
        compare_tracks_by_field(left, right, field)
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.path.cmp(&right.path))
    });
    // Track values may repeat. Map original positions so sorting keeps the exact
    // playing occurrence and does not expand a selection to its duplicates.
    let mut remap = vec![0; indexed.len()];
    for (new, (old, _)) in indexed.iter().enumerate() {
        remap[*old] = new;
    }
    state.current_index = state
        .current_index
        .and_then(|index| remap.get(index).copied());
    state.selected_indices = state
        .selected_indices
        .iter()
        .filter_map(|index| remap.get(*index).copied())
        .collect();
    state.selection_anchor = state
        .selection_anchor
        .and_then(|index| remap.get(index).copied());
    state.playlist_last_click_index = None;
    set_playlist_tracks(state, indexed.into_iter().map(|(_, track)| track).collect());
    normalize_playlist_selection(state);
    state.status = "Playlist Sorted".to_string();
    refresh_shuffle_order(state);
    true
}
fn compare_tracks_by_field(
    left: &Track,
    right: &Track,
    field: PlaylistSortField,
) -> std::cmp::Ordering {
    match field {
        PlaylistSortField::Duration => crate::library::duration(left)
            .unwrap_or(f32::MAX)
            .total_cmp(&crate::library::duration(right).unwrap_or(f32::MAX)),
        _ => playlist_sort_key(left, field).cmp(&playlist_sort_key(right, field)),
    }
}
fn playlist_sort_key(track: &Track, field: PlaylistSortField) -> String {
    match field {
        PlaylistSortField::Title => crate::library::record(track)
            .title
            .unwrap_or_else(|| track.display_title().into())
            .to_lowercase(),
        PlaylistSortField::Artist => crate::library::record(track)
            .artist
            .unwrap_or_else(|| {
                parsed_track_artist(track.display_title())
                    .unwrap_or(track.display_title())
                    .into()
            })
            .to_lowercase(),
        PlaylistSortField::FileName => playlist_file_stem(track).to_ascii_lowercase(),
        PlaylistSortField::Path => track.path.as_deref().unwrap_or("").to_ascii_lowercase(),
        PlaylistSortField::Extension => playlist_path_extension(track).to_ascii_lowercase(),
        PlaylistSortField::Genre => playlist_parent_folder(track).to_ascii_lowercase(),
        PlaylistSortField::Duration => String::new(),
        PlaylistSortField::Tag => format!(
            "{} {} {}",
            parsed_track_artist(track.display_title()).unwrap_or(""),
            parsed_track_title(track.display_title()),
            playlist_file_stem(track)
        )
        .to_ascii_lowercase(),
    }
}
fn parsed_track_artist(title: &str) -> Option<&str> {
    title
        .split_once(" - ")
        .map(|(artist, _)| artist.trim())
        .filter(|artist| !artist.is_empty())
}
fn parsed_track_title(title: &str) -> &str {
    title
        .split_once(" - ")
        .map(|(_, title)| title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or(title)
}
fn playlist_file_stem(track: &Track) -> String {
    track
        .path
        .as_deref()
        .and_then(|path| {
            std::path::Path::new(path)
                .file_stem()
                .or_else(|| std::path::Path::new(path).file_name())
                .and_then(|name| name.to_str())
        })
        .unwrap_or_else(|| track.display_title())
        .to_string()
}
fn playlist_parent_folder(track: &Track) -> String {
    track
        .path
        .as_deref()
        .and_then(|path| std::path::Path::new(path).parent())
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string()
}
fn playlist_path_extension(track: &Track) -> String {
    track
        .path
        .as_deref()
        .and_then(|path| std::path::Path::new(path).extension())
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_string()
}
fn selected_tracks_snapshot(state: &WinampState) -> Vec<Track> {
    state
        .selected_indices
        .iter()
        .filter_map(|index| state.playlist.get(*index).cloned())
        .collect()
}
fn restore_current_and_selection_after_reorder(
    state: &mut WinampState,
    current_track: Option<Track>,
    selected_tracks: Vec<Track>,
) {
    state.current_index = current_track
        .as_ref()
        .and_then(|current| state.playlist.iter().position(|track| track == current))
        .or_else(|| (!state.playlist.is_empty()).then_some(0));
    state.selected_indices = indices_for_tracks(state.playlist.as_slice(), &selected_tracks);
    normalize_playlist_selection(state);
    if state.selected_indices.is_empty() {
        if let Some(current) = state.current_index {
            set_playlist_selection(state, [current]);
        }
    } else {
        state.selection_anchor = state.selected_indices.last().copied();
    }
    if let Some(index) = state.current_index {
        scroll_playlist_to_track(state, index);
    }
}
fn indices_for_tracks(playlist: &[Track], targets: &[Track]) -> Vec<usize> {
    let mut used = vec![false; targets.len()];
    let mut indices = Vec::new();
    for (playlist_index, track) in playlist.iter().enumerate() {
        if let Some(target_index) = targets
            .iter()
            .enumerate()
            .find_map(|(target_index, target)| {
                (!used[target_index] && target == track).then_some(target_index)
            })
        {
            used[target_index] = true;
            indices.push(playlist_index);
        }
    }
    indices
}
fn randomize_playlist(state: MutableState<WinampState>) {
    state.update(|s| if randomize_playlist_tracks(s) {});
}
fn randomize_playlist_tracks(state: &mut WinampState) -> bool {
    if state.playlist.len() < 2 {
        state.status = "Playlist Randomized".to_string();
        return false;
    }
    let current_track = state
        .current_index
        .and_then(|index| state.playlist.get(index))
        .cloned();
    let selected_tracks = selected_tracks_snapshot(state);
    let old_playlist = Rc::clone(&state.playlist);
    let mut order = (0..old_playlist.len()).collect::<Vec<_>>();
    shuffle_indices(&mut order, random_shuffle_seed());
    set_playlist_tracks(
        state,
        order
            .into_iter()
            .map(|index| old_playlist[index].clone())
            .collect(),
    );
    restore_current_and_selection_after_reorder(state, current_track, selected_tracks);
    state.status = "Playlist Randomized".to_string();
    refresh_shuffle_order(state);
    true
}
fn new_playlist(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    if snapshot.playback != PlaybackState::Stopped {
        let _ = audio::stop();
    }
    state.update(|s| {
        clear_playlist_state(s);
        s.status = "New Playlist".to_string();
    });
}
fn import_playlist(state: MutableState<WinampState>) {
    state.update(|app| {
        app.pending_document = Some(PendingDocument::ImportPlaylist);
        app.status = "Importing Playlist".to_string();
    });
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UrlInputMode {
    Media,
    Folder,
}

fn open_network_folder_prompt(state: MutableState<WinampState>) {
    state.update(|s| {
        s.url_input_mode = Some(UrlInputMode::Folder);
        s.url_input_revision = s.url_input_revision.wrapping_add(1);
        s.status = "Enter A WebDAV Folder URL".to_string();
    });
}

/// Taildrive's WebDAV address on every device that runs Tailscale.
const TAILDRIVE: &str = "http://100.100.100.100:8080/";
const TAILDRIVE_HOST: &str = "100.100.100.100";
const TAILDRIVE_PORT: &str = "8080";

/// Completes a typed network folder address. An address without a scheme
/// gets `http://`. The Taildrive host without a port gets Taildrive's port.
/// An address without a path gets the root path.
fn network_folder_address(input: &str) -> String {
    let input = input.trim();
    let (scheme, rest) = match input.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("http".to_owned(), input),
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    if scheme == "http" && authority == TAILDRIVE_HOST {
        format!("{scheme}://{TAILDRIVE_HOST}:{TAILDRIVE_PORT}{path}")
    } else {
        format!("{scheme}://{authority}{path}")
    }
}

/// Whether `address` names Taildrive above a shared folder. Taildrive paths
/// are `/<tailnet>/<machine>/<share>/`. A scan above a share would read every
/// share of every machine.
fn above_taildrive_share(address: &str) -> bool {
    address.strip_prefix(TAILDRIVE).is_some_and(|path| {
        path.split('/')
            .filter(|segment| !segment.is_empty())
            .count()
            < 3
    })
}

fn open_network_folder(state: MutableState<WinampState>, address: String) {
    let address = network_folder_address(&address);
    if above_taildrive_share(&address) {
        state.update(|s| s.status = "Choose A Taildrive Shared Folder".to_string());
        return;
    }
    let folder = match cranpose_services::WebDavFolder::new(
        &address,
        cranpose_services::default_http_client(),
    ) {
        Ok(folder) => folder.handle(),
        Err(error) => {
            state.update(|s| s.status = error.to_string());
            return;
        }
    };
    state.update(|s| {
        s.url_input_mode = None;
        s.folder_scan_revision = s.folder_scan_revision.wrapping_add(1);
        s.folder_autoplay = None;
        s.pending_pick = None;
    });
    cranpose_core::spawn_ui_task(async move {
        consume_folder_stream(state, cranpose::folder_files(folder), true).await;
    });
}

fn open_url_prompt(state: MutableState<WinampState>) {
    state.update(|s| {
        s.url_input_mode = Some(UrlInputMode::Media);
        s.url_input_revision = s.url_input_revision.wrapping_add(1);
        s.status = "Enter A URL".to_string();
    });
}
enum UrlContent {
    Playlist(Vec<Track>),
    Track(Track),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaylistFormat {
    M3u,
    Pls,
}
fn playlist_format_for_extension(extension: &str) -> Option<PlaylistFormat> {
    match extension {
        "m3u" | "m3u8" => Some(PlaylistFormat::M3u),
        "pls" => Some(PlaylistFormat::Pls),
        _ => None,
    }
}
fn playlist_format_for_content_type(content_type: &str) -> Option<PlaylistFormat> {
    let value = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match value.as_str() {
        "audio/x-mpegurl"
        | "audio/mpegurl"
        | "application/x-mpegurl"
        | "application/vnd.apple.mpegurl" => Some(PlaylistFormat::M3u),
        "audio/x-scpls" | "application/pls+xml" => Some(PlaylistFormat::Pls),
        _ => None,
    }
}
fn parse_playlist(input: &str, format: PlaylistFormat, base: PlaylistBase<'_>) -> Vec<Track> {
    match format {
        PlaylistFormat::M3u => parse_m3u_playlist(input, base),
        PlaylistFormat::Pls => parse_pls_playlist(input, base),
    }
}
fn open_url(state: MutableState<WinampState>, url: String) {
    let url = url.trim().to_string();
    if url.is_empty() {
        state.update(|s| s.status = "Enter A URL".to_string());
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        state.update(|s| s.status = "URL Must Be HTTP(S)".to_string());
        return;
    }
    state.update(|s| {
        s.url_input_mode = None;
        s.status = "Opening URL".to_string();
    });
    cranpose_core::spawn_ui_task(async move {
        match url_content(&url).await {
            Ok(UrlContent::Playlist(tracks)) if tracks.is_empty() => {
                state.update(|s| s.status = "Playlist Has No Tracks".to_string());
            }
            Ok(UrlContent::Playlist(tracks)) => {
                let _ = audio::stop();
                state.update(move |s| {
                    replace_playlist_tracks(s, tracks.clone());
                    s.playback = PlaybackState::Stopped;
                    s.status = format!("Loaded {} Track(s) From URL", s.playlist.len());
                });
            }
            Ok(UrlContent::Track(track)) => play_opened_track(state, track),
            Err(message) => state.update(move |s| s.status = message.clone()),
        }
    });
}
// A link opened by address plays at once, as Winamp's Open Location does.
// Without this, a stream added during playback waits at the end of the list.
fn play_opened_track(state: MutableState<WinampState>, track: Track) {
    let index = state.get_non_reactive().playlist.len();
    state.update(|s| {
        append_playlist_tracks(s, vec![track]);
    });
    start_track(state, index);
}
async fn url_content(url: &str) -> Result<UrlContent, String> {
    if let Some(format) = media_extension(url)
        .as_deref()
        .and_then(playlist_format_for_extension)
    {
        let text = fetch_text(url).await?;
        return Ok(UrlContent::Playlist(parse_playlist(
            &text,
            format,
            PlaylistBase::Url(url),
        )));
    }
    if is_supported_playlist_path(url) {
        return Ok(UrlContent::Track(audio::track_from_title_path(
            title_from_url(url),
            url,
        )));
    }
    let response = cranpose_services::default_http_client()
        .send(
            &cranpose_services::HttpRequest::get(url),
            cranpose_services::HttpControl::new(),
        )
        .await
        .map_err(describe_http_error)?
        .error_for_status()
        .map_err(describe_http_error)?;
    let content_type = response
        .header("content-type")
        .unwrap_or_default()
        .to_string();
    if let Some(format) = playlist_format_for_content_type(&content_type) {
        let text = response.read_text().await.map_err(describe_http_error)?;
        return Ok(UrlContent::Playlist(parse_playlist(
            &text,
            format,
            PlaylistBase::Url(url),
        )));
    }
    if content_type
        .split('/')
        .next()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("audio"))
    {
        return Ok(UrlContent::Track(audio::track_from_title_path(
            title_from_url(url),
            url,
        )));
    }
    Err(if content_type.is_empty() {
        "URL Is Not Audio".to_string()
    } else {
        format!("Not Audio: {content_type}")
    })
}
async fn fetch_text(url: &str) -> Result<String, String> {
    cranpose_services::default_http_client()
        .get_text(url)
        .await
        .map_err(describe_http_error)
}
fn describe_http_error(error: cranpose_services::HttpError) -> String {
    match error {
        cranpose_services::HttpError::HttpStatus { status, .. } => format!("URL Returned {status}"),
        cranpose_services::HttpError::RequestFailed { .. } => {
            "Fetch Failed (CORS Or Offline?)".to_string()
        }
        other => format!("URL Error: {other}"),
    }
}
fn export_playlist(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    export_playlist_tracks(state, snapshot.playlist.as_slice());
}
fn export_playlist_tracks(state: MutableState<WinampState>, tracks: &[Track]) {
    if tracks.is_empty() {
        state.update(|s| s.status = "Playlist Empty".to_string());
        return;
    }
    let text = format_m3u_playlist(tracks);
    state.update(|app| {
        app.pending_document = Some(PendingDocument::ExportPlaylist(text));
        app.status = "Exporting Playlist".to_string();
    });
}
fn parse_m3u_playlist(input: &str, base: PlaylistBase<'_>) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut pending_extinf = None::<(Option<f32>, String)>;
    for line in input.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(extinf) = line.strip_prefix("#EXTINF:") {
            pending_extinf = parse_extinf(extinf);
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let resolved_path = resolve_playlist_path(line, base);
        if !is_supported_playlist_path(&resolved_path) {
            pending_extinf = None;
            continue;
        }
        let (duration_seconds, title) = pending_extinf
            .take()
            .unwrap_or_else(|| (None, playlist_title_from_path(&resolved_path)));
        tracks.push(Track {
            title: if title.is_empty() {
                playlist_title_from_path(&resolved_path)
            } else {
                title
            },
            path: Some(resolved_path),
            duration_seconds,
        });
    }
    tracks
}
fn parse_extinf(input: &str) -> Option<(Option<f32>, String)> {
    let (duration, title) = input.split_once(',').unwrap_or((input, ""));
    let duration_seconds = duration
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|duration| *duration > 0.0);
    Some((duration_seconds, title.trim().to_string()))
}
#[derive(Clone, Copy, Debug)]
enum PlaylistBase<'a> {
    None,
    Directory(&'a std::path::Path),
    Url(&'a str),
}
fn resolve_playlist_path(path: &str, base: PlaylistBase<'_>) -> String {
    let path = path.trim();
    if let Some(stripped) = path.strip_prefix("file://") {
        return stripped.to_string();
    }
    if audio::has_uri_scheme(path) {
        return path.to_string();
    }
    match base {
        PlaylistBase::Url(base) => join_url(base, path),
        PlaylistBase::Directory(directory) => {
            let candidate = std::path::Path::new(path);
            if candidate.is_absolute() {
                path.to_string()
            } else {
                directory.join(candidate).to_string_lossy().to_string()
            }
        }
        PlaylistBase::None => path.to_string(),
    }
}
fn join_url(base: &str, relative: &str) -> String {
    if audio::has_uri_scheme(relative) {
        return relative.to_string();
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let Some(scheme_end) = base.find("://") else {
        return relative.to_string();
    };
    let after_scheme = scheme_end + 3;
    let authority_end = base[after_scheme..]
        .find('/')
        .map_or(base.len(), |offset| after_scheme + offset);
    if let Some(stripped) = relative.strip_prefix('/') {
        return format!("{}/{}", &base[..authority_end], stripped);
    }
    let directory_end = base[authority_end..]
        .rfind('/')
        .map_or(authority_end, |offset| authority_end + offset);
    format!("{}/{}", &base[..directory_end], relative)
}
fn media_extension(path: &str) -> Option<String> {
    let trimmed = path.split(['?', '#']).next().unwrap_or(path);
    std::path::Path::new(trimmed)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
}
fn is_supported_playlist_path(path: &str) -> bool {
    media_extension(path).is_some_and(|extension| {
        audio::supported_audio_extensions()
            .iter()
            .any(|candidate| *candidate == extension)
    })
}
// A stream address such as `https://radio.example:9152/;` names no file, so
// its server names the stream.
fn title_from_url(url: &str) -> String {
    let address = url.split(['?', '#']).next().unwrap_or(url);
    let Some((_, rest)) = address.split_once("://") else {
        return playlist_title_from_path(address);
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if name.chars().any(char::is_alphanumeric) {
        return playlist_title_from_path(path);
    }
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    if host.is_empty() {
        playlist_title_from_path(path)
    } else {
        host.to_owned()
    }
}
fn parse_pls_playlist(input: &str, base: PlaylistBase<'_>) -> Vec<Track> {
    type Entry = (Option<String>, Option<String>, Option<f32>);
    let mut entries: std::collections::BTreeMap<u32, Entry> = std::collections::BTreeMap::new();
    for line in input.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let index_of = |prefix: &str| {
            key.strip_prefix(prefix)
                .and_then(|index| index.parse::<u32>().ok())
        };
        if let Some(index) = index_of("file") {
            entries.entry(index).or_default().0 = Some(value.to_string());
        } else if let Some(index) = index_of("title") {
            entries.entry(index).or_default().1 = Some(value.to_string());
        } else if let Some(index) = index_of("length") {
            entries.entry(index).or_default().2 =
                value.parse::<f32>().ok().filter(|seconds| *seconds > 0.0);
        }
    }
    entries
        .into_values()
        .filter_map(|(file, title, duration_seconds)| {
            let resolved = resolve_playlist_path(&file?, base);
            if !is_supported_playlist_path(&resolved) {
                return None;
            }
            Some(Track {
                title: title
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| playlist_title_from_path(&resolved)),
                path: Some(resolved),
                duration_seconds,
            })
        })
        .collect()
}
fn playlist_title_from_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .or_else(|| std::path::Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Untitled")
        .to_string()
}
fn format_m3u_playlist(playlist: &[Track]) -> String {
    let mut lines = vec!["#EXTM3U".to_string()];
    for track in playlist {
        if let Some(duration) = track.duration_seconds {
            lines.push(format!(
                "#EXTINF:{},{}",
                duration.round().max(0.0) as u32,
                track.display_title()
            ));
        }
        lines.push(
            track
                .path
                .clone()
                .unwrap_or_else(|| track.display_title().to_string()),
        );
    }
    lines.join("\n") + "\n"
}
fn scroll_playlist_to_track(state: &mut WinampState, index: usize) {
    state.playlist_scroll = playlist_scroll_for_track(
        index,
        state.playlist.len(),
        state.playlist_visible_rows,
        state.playlist_scroll,
    );
}
fn playlist_scroll_for_track(
    index: usize,
    len: usize,
    visible_rows: usize,
    current_scroll: f32,
) -> f32 {
    if len <= 1 {
        return 0.0;
    }
    let visible_rows = visible_rows.max(1).min(len);
    let max_start = len.saturating_sub(visible_rows);
    if max_start == 0 {
        return 0.0;
    }
    let first_visible =
        ((current_scroll.clamp(0.0, 1.0) * max_start as f32).round() as usize).min(max_start);
    let last_visible = first_visible + visible_rows - 1;
    let index = index.min(len - 1);
    if (first_visible..=last_visible).contains(&index) {
        return current_scroll.clamp(0.0, 1.0);
    }
    let centered_start = index.saturating_sub(visible_rows / 2).min(max_start);
    centered_start as f32 / max_start as f32
}
fn refresh_shuffle_order(state: &mut WinampState) {
    if !state.shuffle {
        state.shuffle_order.clear();
    }
    let len = state.playlist.len();
    if len == 0 {
        state.shuffle_order.clear();
        return;
    }
    let current = state.current_index.unwrap_or(0).min(len - 1);
    state.shuffle_order = shuffled_order(len, current);
}
fn sync_shuffle_order_to_current(state: &mut WinampState, index: usize) {
    if !state.shuffle {
        state.shuffle_order.clear();
        return;
    }
    if !valid_shuffle_order(&state.shuffle_order, state.playlist.len()) {
        state.shuffle_order = shuffled_order(state.playlist.len(), index);
    }
}
fn valid_shuffle_order(order: &[usize], len: usize) -> bool {
    if order.len() != len {
        return false;
    }
    let mut seen = vec![false; len];
    for &index in order {
        if index >= len || seen[index] {
            return false;
        }
        seen[index] = true;
    }
    true
}
fn shuffled_order(len: usize, first: usize) -> Vec<usize> {
    shuffled_order_with_seed(len, first, random_shuffle_seed())
}
fn shuffled_order_with_seed(len: usize, first: usize, seed: u64) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    let first = first.min(len - 1);
    let mut rest = (0..len).filter(|index| *index != first).collect::<Vec<_>>();
    shuffle_indices(&mut rest, seed);
    let mut order = Vec::with_capacity(len);
    order.push(first);
    order.extend(rest);
    order
}
fn shuffle_indices(indices: &mut [usize], mut seed: u64) {
    for i in (1..indices.len()).rev() {
        seed = next_shuffle_seed(seed);
        let j = (seed as usize) % (i + 1);
        indices.swap(i, j);
    }
}
fn next_shuffle_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407)
}
fn random_shuffle_seed() -> u64 {
    getrandom::u64().unwrap_or(0x9e37_79b9_7f4a_7c15)
}
/// Winamp's keys, anywhere in the player, while Skin Studio does not hold the
/// keyboard.
#[composable]
fn WinampKeyboard(state: MutableState<WinampState>) {
    cranpose_ui::UnhandledKeyEvents(move |event| {
        if state.get_non_reactive().studio_open {
            return false;
        }
        if let Some(window) = keys::window_key(event) {
            state.update(|s| toggle_winamp_window(s, window));
            return true;
        }
        let Some(key) = keys::winamp_key(event) else {
            return false;
        };
        press_winamp_key(state, key);
        true
    });
    // However its windows were closed, one stays open: a player with none
    // left would have nothing to press Alt+W in.
    let snapshot = state.get();
    if !snapshot.main_visible && !snapshot.eq_visible && !snapshot.playlist_visible {
        cranpose_core::SideEffect(move || state.update(|s| s.main_visible = true));
    }
}
/// Opens or closes one of Winamp's windows, never the last one open.
fn toggle_winamp_window(s: &mut WinampState, window: keys::WinampWindowKey) {
    use keys::WinampWindowKey;
    match window {
        WinampWindowKey::Main => {
            if s.main_visible && !s.eq_visible && !s.playlist_visible {
                return;
            }
            s.main_visible = !s.main_visible;
        }
        WinampWindowKey::Playlist => s.playlist_visible = !s.playlist_visible,
        WinampWindowKey::Equalizer => s.eq_visible = !s.eq_visible,
    }
    if !s.main_visible && !s.eq_visible && !s.playlist_visible {
        s.main_visible = true;
    }
}
fn press_winamp_key(state: MutableState<WinampState>, key: keys::WinampKey) {
    use keys::WinampKey;
    match key {
        WinampKey::Previous => previous_track(state),
        WinampKey::Play => play_or_resume(state),
        WinampKey::Pause if state.get_non_reactive().playback == PlaybackState::Paused => {
            play_or_resume(state)
        }
        WinampKey::Pause => pause_playback(state),
        WinampKey::Stop => stop_playback(state),
        WinampKey::Next => next_track(state),
        WinampKey::SeekBack => seek_by(state, -keys::SEEK_STEP_SECONDS),
        WinampKey::SeekForward => seek_by(state, keys::SEEK_STEP_SECONDS),
        WinampKey::VolumeUp => state.update(|s| s.volume = clamp01(s.volume + keys::VOLUME_STEP)),
        WinampKey::VolumeDown => state.update(|s| s.volume = clamp01(s.volume - keys::VOLUME_STEP)),
        WinampKey::OpenFiles => request_pick(state, false, false),
    }
}
fn seek_by(state: MutableState<WinampState>, seconds: f32) {
    let snapshot = state.get_non_reactive();
    let Some((elapsed, fraction)) =
        keys::seek_target(snapshot.elapsed_seconds, snapshot.duration_seconds, seconds)
    else {
        return;
    };
    match audio::seek_fraction(fraction) {
        Ok(()) => state.update(|s| {
            s.position = fraction;
            s.elapsed_seconds = elapsed;
        }),
        Err(error) => state.update(|s| s.status = error),
    }
}
fn play_or_resume(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    if snapshot.playback == PlaybackState::Paused {
        match audio::resume() {
            Ok(()) => {
                state.update(|s| {
                    s.playback = PlaybackState::Playing;
                    s.status = current_track_status(s, "Playing");
                });
            }
            Err(error) => state.update(|s| s.status = error),
        }
        return;
    }
    let Some(index) = snapshot
        .current_index
        .or_else(|| (!snapshot.playlist.is_empty()).then_some(0))
    else {
        state.update(|s| s.status = "Open File".to_string());
        return;
    };
    #[cfg(target_arch = "wasm32")]
    if snapshot
        .playlist
        .get(index)
        .map(|track| track.path.is_none())
        .unwrap_or(false)
    {
        match audio::resume() {
            Ok(()) => {
                state.update(|s| {
                    s.playback = PlaybackState::Playing;
                    s.status = current_track_status(s, "Playing");
                });
            }
            Err(error) => state.update(|s| s.status = error),
        }
        return;
    }
    start_track(state, index);
}
fn pause_playback(state: MutableState<WinampState>) {
    match audio::pause() {
        Ok(()) => {
            state.update(|s| {
                s.playback = PlaybackState::Paused;
                s.status = current_track_status(s, "Paused");
            });
        }
        Err(error) => state.update(|s| s.status = error),
    }
}
fn stop_playback(state: MutableState<WinampState>) {
    state.update(|s| s.folder_autoplay = None);
    match audio::stop() {
        Ok(()) => {
            state.update(|s| {
                s.playback = PlaybackState::Stopped;
                s.position = 0.0;
                s.elapsed_seconds = 0.0;
                s.title_marquee_phase = 0.0;
                s.status = "Stopped".to_string();
            });
        }
        Err(error) => state.update(|s| s.status = error),
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TrackDirection {
    Next,
    Previous,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TrackAdvanceMode {
    Manual,
    Automatic,
}
fn next_track(state: MutableState<WinampState>) {
    advance_track(state, TrackDirection::Next, TrackAdvanceMode::Manual);
}
fn previous_track(state: MutableState<WinampState>) {
    advance_track(state, TrackDirection::Previous, TrackAdvanceMode::Manual);
}
fn advance_finished_track(state: MutableState<WinampState>) {
    #[cfg(not(target_arch = "wasm32"))]
    sync_record_play(&state.get_non_reactive());
    advance_track(state, TrackDirection::Next, TrackAdvanceMode::Automatic);
}
fn advance_track(
    state: MutableState<WinampState>,
    direction: TrackDirection,
    mode: TrackAdvanceMode,
) {
    let snapshot = state.get_non_reactive();
    if snapshot.playlist.is_empty() {
        state.update(|s| {
            s.status = "Open File".to_string();
        });
        return;
    }
    let Some(plan) = playlist_advance_plan(&snapshot, direction, mode) else {
        finish_playlist(state);
        return;
    };
    if let Some(order) = plan.shuffle_order {
        state.update(|s| s.shuffle_order = order);
    }
    start_track(state, plan.index);
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct TrackAdvancePlan {
    index: usize,
    shuffle_order: Option<Vec<usize>>,
}
fn playlist_advance_plan(
    state: &WinampState,
    direction: TrackDirection,
    mode: TrackAdvanceMode,
) -> Option<TrackAdvancePlan> {
    let len = state.playlist.len();
    if len == 0 {
        return None;
    }
    let current = state.current_index.unwrap_or(0).min(len - 1);
    let should_wrap = mode == TrackAdvanceMode::Manual || state.repeat;
    if state.shuffle {
        return shuffled_advance_plan(state, direction, should_wrap);
    }
    let index = sequential_advance_index(len, current, direction, should_wrap)?;
    Some(TrackAdvancePlan {
        index,
        shuffle_order: None,
    })
}
fn sequential_advance_index(
    len: usize,
    current: usize,
    direction: TrackDirection,
    should_wrap: bool,
) -> Option<usize> {
    match direction {
        TrackDirection::Next if current + 1 < len => Some(current + 1),
        TrackDirection::Next if should_wrap => Some(0),
        TrackDirection::Previous if current > 0 => Some(current - 1),
        TrackDirection::Previous if should_wrap => Some(len - 1),
        _ => None,
    }
}
fn shuffled_advance_plan(
    state: &WinampState,
    direction: TrackDirection,
    should_wrap: bool,
) -> Option<TrackAdvancePlan> {
    let len = state.playlist.len();
    let current = state.current_index.unwrap_or(0).min(len - 1);
    let mut replacement_order = None;
    let mut order = if valid_shuffle_order(&state.shuffle_order, len) {
        state.shuffle_order.clone()
    } else {
        let order = shuffled_order(len, current);
        replacement_order = Some(order.clone());
        order
    };
    let cursor = order
        .iter()
        .position(|index| *index == current)
        .unwrap_or(0);
    let index = match direction {
        TrackDirection::Next if cursor + 1 < order.len() => order[cursor + 1],
        TrackDirection::Next if should_wrap => {
            order = shuffled_order(len, current);
            let next_index = if order.len() > 1 { order[1] } else { order[0] };
            replacement_order = Some(order);
            next_index
        }
        TrackDirection::Previous if cursor > 0 => order[cursor - 1],
        TrackDirection::Previous if should_wrap => order[order.len() - 1],
        _ => return None,
    };
    Some(TrackAdvancePlan {
        index,
        shuffle_order: replacement_order,
    })
}
fn finish_playlist(state: MutableState<WinampState>) {
    let stop_result = audio::stop();
    state.update(|s| {
        s.playback = PlaybackState::Stopped;
        s.title_marquee_phase = 0.0;
        s.status = match stop_result {
            Ok(()) => "Stopped".to_string(),
            Err(error) => error,
        };
    });
}
fn playlist_entry_url(track: &Track) -> Option<&str> {
    let path = track.path.as_deref()?;
    if !(path.starts_with("http://") || path.starts_with("https://")) {
        return None;
    }
    media_extension(path)
        .as_deref()
        .and_then(playlist_format_for_extension)
        .map(|_| path)
}
fn resolve_playlist_entry(state: MutableState<WinampState>, index: usize, url: String) {
    state.update(|s| s.status = "Connecting".to_string());
    cranpose_core::spawn_ui_task(async move {
        let tracks = match url_content(&url).await {
            Ok(UrlContent::Playlist(tracks)) if !tracks.is_empty() => tracks,
            Ok(_) => {
                fail_playlist_entry(state, index, &url, "Playlist Has No Tracks");
                return;
            }
            Err(message) => {
                fail_playlist_entry(state, index, &url, &message);
                return;
            }
        };
        let Some(at) = playlist_entry_index(&state.get_non_reactive(), &url) else {
            state.update(|s| s.status = "Entry Removed".to_string());
            return;
        };
        let added = tracks.len();
        state.update(move |s| {
            if playlist_entry_index(s, &url) != Some(at) {
                return;
            }
            playlist_tracks_mut(s).splice(at..=at, tracks.iter().cloned());
            refresh_shuffle_order(s);
            s.status = format!("Loaded {added} Track(s)");
        });
        start_track(state, at);
    });
}
fn fail_playlist_entry(state: MutableState<WinampState>, index: usize, url: &str, message: &str) {
    let url = url.to_string();
    let message = message.to_string();
    state.update(move |s| {
        let at = playlist_entry_index(s, &url).unwrap_or(index);
        s.current_index = Some(at);
        set_playlist_selection(s, [at]);
        scroll_playlist_to_track(s, at);
        s.playback = PlaybackState::Stopped;
        s.title_marquee_phase = 0.0;
        s.status = message.clone();
    });
}
fn playlist_entry_index(state: &WinampState, url: &str) -> Option<usize> {
    state
        .playlist
        .iter()
        .position(|track| track.path.as_deref() == Some(url))
}
fn resume_folder_autoplay(state: MutableState<WinampState>) {
    let snapshot = state.get_non_reactive();
    if let Some(FolderAutoplay::Waiting(index)) = snapshot.folder_autoplay {
        if index < snapshot.playlist.len() {
            state.update(|s| s.folder_autoplay = Some(FolderAutoplay::Opening(index)));
            start_track_inner(state, index);
        }
    }
}
fn start_track(state: MutableState<WinampState>, index: usize) {
    state.update(|s| s.folder_autoplay = None);
    start_track_inner(state, index);
}
fn start_track_inner(state: MutableState<WinampState>, index: usize) {
    #[cfg(not(target_arch = "wasm32"))]
    state.update(|s| {
        if !matches!(s.pending_resume, Some((cued, _)) if cued == index) {
            s.pending_resume = None;
        }
    });
    let snapshot = state.get_non_reactive();
    let Some(track) = snapshot.playlist.get(index).cloned() else {
        state.update(|s| s.status = "Track Missing".to_string());
        return;
    };
    state.update(|s| {
        s.current_index = Some(index);
        set_playlist_selection(s, [index]);
        scroll_playlist_to_track(s, index);
        s.status = format!("Opening {}", track.display_title());
    });
    if let Some(url) = playlist_entry_url(&track) {
        resolve_playlist_entry(state, index, url.to_string());
        return;
    }
    #[cfg(target_arch = "wasm32")]
    if track.path.is_none() {
        match audio::seek_fraction(0.0).and_then(|()| audio::resume()) {
            Ok(()) => {
                state.update(|s| {
                    s.current_index = Some(index);
                    set_playlist_selection(s, [index]);
                    scroll_playlist_to_track(s, index);
                    sync_shuffle_order_to_current(s, index);
                    s.playback = PlaybackState::Playing;
                    s.position = 0.0;
                    s.elapsed_seconds = 0.0;
                    s.duration_seconds = None;
                    s.title_marquee_phase = 0.0;
                    s.status = audio::playing_status(&track);
                });
            }
            Err(error) => state.update(|s| {
                s.current_index = Some(index);
                set_playlist_selection(s, [index]);
                scroll_playlist_to_track(s, index);
                s.playback = PlaybackState::Stopped;
                s.title_marquee_phase = 0.0;
                s.status = error;
            }),
        }
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let settings = audio::PlaybackSettings {
            volume: snapshot.volume,
            balance: snapshot.balance,
            equalizer_enabled: snapshot.eq_enabled,
            equalizer_values: snapshot.eq_values,
        };
        // The library index belongs to the UI thread. Carry its metadata into
        // the worker that opens the original audio source.
        let item = audio::media_item(&track);
        launch_blocking(
            move || {
                item.ok_or_else(|| "track has no source".to_string())
                    .and_then(|item| audio::play_item(item, settings))
            },
            move |result| {
                finish_track_start(state, index, &track, result.and_then(|played| played))
            },
        );
    }
    #[cfg(target_arch = "wasm32")]
    finish_track_start(
        state,
        index,
        &track,
        audio::play_track(
            &track,
            audio::PlaybackSettings {
                volume: snapshot.volume,
                balance: snapshot.balance,
                equalizer_enabled: snapshot.eq_enabled,
                equalizer_values: snapshot.eq_values,
            },
        ),
    );
}
fn finish_track_start(
    state: MutableState<WinampState>,
    index: usize,
    track: &Track,
    result: Result<(), String>,
) {
    let snapshot = state.get_non_reactive();
    if snapshot.current_index != Some(index)
        || snapshot.playlist.get(index).and_then(|t| t.path.as_ref()) != track.path.as_ref()
    {
        return;
    }
    match result {
        Ok(()) => state.update(|s| {
            if s.folder_autoplay == Some(FolderAutoplay::Opening(index)) {
                s.folder_autoplay = Some(FolderAutoplay::AwaitingAudio(index));
            }
            sync_shuffle_order_to_current(s, index);
            s.playback = PlaybackState::Playing;
            s.position = 0.0;
            s.elapsed_seconds = 0.0;
            s.duration_seconds = None;
            s.title_marquee_phase = 0.0;
            s.status = audio::playing_status(track);
        }),
        Err(error) => {
            log::warn!(target: "cranamp::picker", "Cannot play {}: {error}", track.display_title());
            state.update(|s| {
                apply_playback_failure_in_state(s, &error);
                if matches!(s.folder_autoplay, Some(FolderAutoplay::Opening(at) | FolderAutoplay::AwaitingAudio(at)) if at == index) {
                    s.folder_autoplay = Some(FolderAutoplay::Waiting(index + 1));
                }
            });
            resume_folder_autoplay(state);
        }
    }
}

fn handle_playlist_row_click(state: MutableState<WinampState>, index: usize, modifiers: Modifiers) {
    let now_ms = current_time_ms();
    let should_play =
        state.update(|s| handle_playlist_row_click_in_state(s, index, now_ms, modifiers));
    if should_play {
        start_track(state, index);
    }
}
fn handle_playlist_row_click_in_state(
    state: &mut WinampState,
    index: usize,
    now_ms: u64,
    modifiers: Modifiers,
) -> bool {
    if index >= state.playlist.len() {
        state.status = "Track Missing".to_string();
        return false;
    }
    let should_play = state.playlist_last_click_index == Some(index)
        && now_ms.saturating_sub(state.playlist_last_click_ms) <= PLAYLIST_DOUBLE_CLICK_MS
        && !(modifiers.shift || modifiers.ctrl);
    if should_play {
        state.playlist_last_click_index = None;
        state.playlist_last_click_ms = 0;
        return true;
    }
    select_playlist_row_in_state(state, index, modifiers);
    state.playlist_last_click_index = Some(index);
    state.playlist_last_click_ms = now_ms;
    false
}
fn select_playlist_row_in_state(state: &mut WinampState, index: usize, modifiers: Modifiers) {
    if index >= state.playlist.len() {
        state.status = "Track Missing".to_string();
        return;
    }
    if modifiers.shift {
        let anchor = state
            .selection_anchor
            .or_else(|| state.selected_indices.last().copied())
            .or(state.current_index)
            .unwrap_or(index)
            .min(state.playlist.len() - 1);
        let (start, end) = if anchor <= index {
            (anchor, index)
        } else {
            (index, anchor)
        };
        let range = start..=end;
        if modifiers.ctrl {
            state.selected_indices.extend(range);
            normalize_playlist_selection(state);
        } else {
            set_playlist_selection(state, range);
        }
        state.selection_anchor = Some(anchor);
    } else if modifiers.ctrl {
        if state.selected_indices.contains(&index) {
            state.selected_indices.retain(|selected| *selected != index);
            normalize_playlist_selection(state);
        } else {
            state.selected_indices.push(index);
            normalize_playlist_selection(state);
            state.selection_anchor = Some(index);
        }
    } else {
        set_playlist_selection(state, [index]);
    }
    scroll_playlist_to_track(state, index);
    state.status = if state.selected_indices.len() == 1 {
        state
            .playlist
            .get(index)
            .map(|track| format!("Selected {}", track.display_title()))
            .unwrap_or_else(|| "Selected".to_string())
    } else {
        format!("Selected {} Track(s)", state.selected_indices.len())
    };
}
fn current_time_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
fn current_track_status(state: &WinampState, prefix: &str) -> String {
    state
        .current_index
        .and_then(|index| state.playlist.get(index))
        .map(|track| format!("{prefix} {}", track.display_title()))
        .unwrap_or_else(|| prefix.to_string())
}
#[derive(Clone, Debug, PartialEq)]
struct SavedTrack {
    title: String,
    path: String,
    duration_seconds: Option<f32>,
}
#[derive(Clone, Debug, PartialEq)]
struct SavedPlayerState {
    shuffle: bool,
    repeat: bool,
    eq_visible: bool,
    playlist_visible: bool,
    main_shaded: bool,
    main_visible: bool,
    vis_mode: vis::VisMode,
    eq_enabled: bool,
    eq_auto: bool,
    eq_values: [f32; 11],
    skin_path: Option<String>,
    playlist_scroll: f32,
    volume: f32,
    balance: f32,
    current_index: Option<usize>,
    tracks: Vec<SavedTrack>,
}
#[derive(Clone, Debug, PartialEq)]
struct SavedPlayerStateKey {
    shuffle: bool,
    repeat: bool,
    eq_visible: bool,
    playlist_visible: bool,
    main_shaded: bool,
    main_visible: bool,
    vis_mode: vis::VisMode,
    eq_enabled: bool,
    eq_auto: bool,
    eq_values: [f32; 11],
    skin_path: Option<String>,
    playlist_scroll: f32,
    volume: f32,
    balance: f32,
    current_index: Option<usize>,
    playlist_identity: usize,
    playlist_len: usize,
}
impl SavedPlayerStateKey {
    fn from_state(state: &WinampState) -> Self {
        Self {
            shuffle: state.shuffle,
            repeat: state.repeat,
            eq_visible: state.eq_visible,
            playlist_visible: state.playlist_visible,
            main_shaded: state.main_shaded,
            main_visible: state.main_visible,
            vis_mode: state.vis_mode,
            eq_enabled: state.eq_enabled,
            eq_auto: state.eq_auto,
            eq_values: state.eq_values.map(clamp01),
            skin_path: state.skin_path.clone(),
            playlist_scroll: clamp01(state.playlist_scroll),
            volume: clamp01(state.volume),
            balance: clamp01(state.balance),
            current_index: state.current_index,
            playlist_identity: Rc::as_ptr(&state.playlist) as *const () as usize,
            playlist_len: state.playlist.len(),
        }
    }
}
impl Default for SavedPlayerState {
    fn default() -> Self {
        Self::from_state(&WinampState::default())
    }
}
impl SavedPlayerState {
    fn from_state(state: &WinampState) -> Self {
        let mut current_index = None;
        let mut tracks = Vec::new();
        for (index, track) in state.playlist.iter().enumerate() {
            let Some(path) = track.path.as_ref().filter(|path| !path.is_empty()) else {
                continue;
            };
            if state.current_index == Some(index) {
                current_index = Some(tracks.len());
            }
            tracks.push(SavedTrack {
                title: track.title.clone(),
                path: path.clone(),
                duration_seconds: track.duration_seconds,
            });
        }
        Self {
            shuffle: state.shuffle,
            repeat: state.repeat,
            eq_visible: state.eq_visible,
            playlist_visible: state.playlist_visible,
            main_shaded: state.main_shaded,
            main_visible: state.main_visible,
            vis_mode: state.vis_mode,
            eq_enabled: state.eq_enabled,
            eq_auto: state.eq_auto,
            eq_values: state.eq_values.map(clamp01),
            skin_path: state.skin_path.clone(),
            playlist_scroll: clamp01(state.playlist_scroll),
            volume: clamp01(state.volume),
            balance: clamp01(state.balance),
            current_index,
            tracks,
        }
    }
}
fn restore_saved_player_state(saved: SavedPlayerState) -> WinampState {
    let mut state = WinampState {
        shuffle: saved.shuffle,
        repeat: saved.repeat,
        eq_visible: saved.eq_visible,
        playlist_visible: saved.playlist_visible,
        main_shaded: saved.main_shaded,
        main_visible: saved.main_visible,
        vis_mode: saved.vis_mode,
        eq_enabled: saved.eq_enabled,
        eq_auto: saved.eq_auto,
        eq_values: saved.eq_values.map(clamp01),
        skin_path: valid_saved_skin_path(saved.skin_path),
        playlist_scroll: clamp01(saved.playlist_scroll),
        volume: clamp01(saved.volume),
        balance: clamp01(saved.balance),
        ..WinampState::default()
    };
    let saved_current_index = saved.current_index;
    let mut restored_current_index = None;
    let mut tracks = Vec::new();
    for (saved_index, track) in saved.tracks.into_iter().enumerate() {
        let Some(track) = restore_saved_track(track) else {
            continue;
        };
        if saved_current_index == Some(saved_index) {
            restored_current_index = Some(tracks.len());
        }
        tracks.push(track);
    }
    set_playlist_tracks(&mut state, tracks);
    if !state.playlist.is_empty() {
        state.current_index = restored_current_index.or(Some(0));
        if let Some(index) = state.current_index {
            set_playlist_selection(&mut state, [index]);
        }
        state.status = format!("Restored {} Track(s)", state.playlist.len());
    }
    state
}
fn restore_saved_track(track: SavedTrack) -> Option<Track> {
    if track.path.is_empty() {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !audio::has_uri_scheme(&track.path) && !std::path::Path::new(&track.path).is_file() {
        return None;
    }
    let title = if track.title.is_empty() {
        "Untitled".to_string()
    } else {
        track.title
    };
    let mut restored = audio::track_from_title_path(title, track.path);
    if track.duration_seconds.is_some() {
        restored.duration_seconds = track.duration_seconds;
    }
    Some(restored)
}
fn valid_saved_skin_path(path: Option<String>) -> Option<String> {
    let path = path.filter(|path| !path.is_empty())?;
    if bundled_skin_entry(&path).is_some() {
        return Some(path);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::path::Path::new(&path).is_file().then_some(path)
    }
    #[cfg(target_arch = "wasm32")]
    {
        browser_skins::load(cranpose_services::preferences().as_ref(), &path)
            .ok()
            .map(|_| path)
    }
}
fn serialize_player_state(config: &SavedPlayerState) -> String {
    let mut lines = vec![
        "version=1".to_string(),
        format!("shuffle={}", bool_value(config.shuffle)),
        format!("repeat={}", bool_value(config.repeat)),
        format!("eq_visible={}", bool_value(config.eq_visible)),
        format!("playlist_visible={}", bool_value(config.playlist_visible)),
        format!("main_shaded={}", bool_value(config.main_shaded)),
        format!("main_visible={}", bool_value(config.main_visible)),
        format!("vis_mode={}", config.vis_mode.name()),
        format!("eq_enabled={}", bool_value(config.eq_enabled)),
        format!("eq_auto={}", bool_value(config.eq_auto)),
        format!("playlist_scroll={:.6}", clamp01(config.playlist_scroll)),
        format!("volume={:.6}", clamp01(config.volume)),
        format!("balance={:.6}", clamp01(config.balance)),
        format!(
            "skin_path={}",
            config
                .skin_path
                .as_deref()
                .map(hex_encode)
                .unwrap_or_default()
        ),
        format!(
            "current_index={}",
            config
                .current_index
                .map(|index| index.to_string())
                .unwrap_or_default()
        ),
        format!(
            "eq_values={}",
            config
                .eq_values
                .iter()
                .map(|value| format!("{:.6}", clamp01(*value)))
                .collect::<Vec<_>>()
                .join(",")
        ),
    ];
    for track in &config.tracks {
        let duration = track
            .duration_seconds
            .filter(|duration| *duration > 0.0)
            .map(|duration| format!("{duration:.3}"))
            .unwrap_or_default();
        lines.push(format!(
            "track={}\t{}\t{}",
            hex_encode(&track.title),
            hex_encode(&track.path),
            duration
        ));
    }
    lines.join("\n") + "\n"
}
fn parse_player_state(input: &str) -> SavedPlayerState {
    let mut config = SavedPlayerState::default();
    config.tracks.clear();
    config.current_index = None;
    for line in input.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        apply_player_state_value(&mut config, key.trim(), value.trim());
    }
    config
}
fn apply_player_state_value(config: &mut SavedPlayerState, key: &str, value: &str) {
    match key {
        "shuffle" => update_bool(&mut config.shuffle, value),
        "repeat" => update_bool(&mut config.repeat, value),
        "eq_visible" => update_bool(&mut config.eq_visible, value),
        "playlist_visible" => update_bool(&mut config.playlist_visible, value),
        "main_shaded" => update_bool(&mut config.main_shaded, value),
        "main_visible" => update_bool(&mut config.main_visible, value),
        "vis_mode" => {
            if let Some(mode) = vis::VisMode::parse(value) {
                config.vis_mode = mode;
            }
        }
        "eq_enabled" => update_bool(&mut config.eq_enabled, value),
        "eq_auto" => update_bool(&mut config.eq_auto, value),
        "playlist_scroll" => update_f32(&mut config.playlist_scroll, value),
        "volume" => update_f32(&mut config.volume, value),
        "balance" => update_f32(&mut config.balance, value),
        "skin_path" => config.skin_path = parse_optional_hex_string(value),
        "current_index" => config.current_index = parse_optional_usize(value),
        "eq_values" => {
            if let Some(values) = parse_eq_values(value) {
                config.eq_values = values;
            }
        }
        "track" => {
            if let Some(track) = parse_saved_track(value) {
                config.tracks.push(track);
            }
        }
        _ => {}
    }
}
fn bool_value(value: bool) -> &'static str {
    if value {
        "1"
    } else {
        "0"
    }
}
fn update_bool(target: &mut bool, value: &str) {
    match value {
        "1" | "true" | "on" => *target = true,
        "0" | "false" | "off" => *target = false,
        _ => {}
    }
}
fn update_f32(target: &mut f32, value: &str) {
    if let Ok(parsed) = value.parse::<f32>() {
        *target = clamp01(parsed);
    }
}
fn parse_optional_usize(value: &str) -> Option<usize> {
    if value.is_empty() || value == "none" {
        None
    } else {
        value.parse::<usize>().ok()
    }
}
fn parse_optional_hex_string(value: &str) -> Option<String> {
    if value.is_empty() || value == "none" {
        None
    } else {
        hex_decode(value)
    }
}
fn parse_eq_values(value: &str) -> Option<[f32; 11]> {
    let values = value
        .split(',')
        .map(str::trim)
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    values
        .try_into()
        .ok()
        .map(|values: [f32; 11]| values.map(clamp01))
}
fn parse_saved_track(value: &str) -> Option<SavedTrack> {
    let (title, path) = value.split_once('\t')?;
    let (path, duration) = path.split_once('\t').unwrap_or((path, ""));
    Some(SavedTrack {
        title: hex_decode(title)?,
        path: hex_decode(path)?,
        duration_seconds: duration
            .parse::<f32>()
            .ok()
            .filter(|duration| *duration > 0.0),
    })
}
fn hex_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}
fn hex_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut output = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        output.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
    }
    String::from_utf8(output).ok()
}
const PLAYER_STATE_KEY: &str = "cranamp.player";
fn load_saved_player_state() -> Option<SavedPlayerState> {
    cranpose_services::preferences()
        .get(PLAYER_STATE_KEY)
        .map(|text| parse_player_state(&text))
}
fn save_player_state(config: &SavedPlayerState) -> Result<(), String> {
    cranpose_services::preferences()
        .set(PLAYER_STATE_KEY, &serialize_player_state(config))
        .map_err(|error| error.to_string())
}
fn launch_blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    on_ui: impl FnOnce(Result<T, String>) + 'static,
) {
    #[cfg(target_arch = "wasm32")]
    {
        on_ui(Ok(work()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let started = cranpose_core::launchBlocking(work, move |result| {
            on_ui(result.map_err(|error| error.to_string()));
        });
        if let Err(error) = started {
            log::warn!(target: "cranamp::blocking", "background work did not start: {error}");
        }
    }
}
fn save_player_state_background(config: SavedPlayerState) {
    launch_blocking(
        move || {
            let _ = save_player_state(&config);
        },
        |_| {},
    );
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn sync_config_path() -> std::path::PathBuf {
    app_config_dir().join("sync.conf")
}
const WINAMP_NATIVE_HOST_OFFSET_X: f32 = 640.0;
const WINAMP_NATIVE_HOST_OFFSET_Y: f32 = 118.0;
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SavedWindowConfig {
    position: Option<Point>,
    size: Option<Size>,
}
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SavedWinampWindowConfig {
    main: SavedWindowConfig,
    equalizer: SavedWindowConfig,
    playlist: SavedWindowConfig,
    stack: SavedWindowConfig,
}
#[cfg(not(target_arch = "wasm32"))]
impl SavedWinampWindowConfig {
    fn from_states(peer_windows: WinampPeerWindowStates) -> Self {
        let scale = peer_windows.scale.get_non_reactive();
        let playlist = peer_windows.playlist.size_non_reactive();
        Self {
            main: SavedWindowConfig {
                position: peer_windows.main.position_non_reactive(),
                size: Some(peer_windows.main.size_non_reactive()),
            },
            equalizer: SavedWindowConfig {
                position: peer_windows.equalizer.position_non_reactive(),
                size: Some(peer_windows.equalizer.size_non_reactive()),
            },
            playlist: SavedWindowConfig {
                position: peer_windows.playlist.position_non_reactive(),
                size: Some(Size::new(playlist.width / scale, playlist.height / scale)),
            },
            stack: SavedWindowConfig {
                position: None,
                size: Some(peer_windows.stack.get_non_reactive()),
            },
        }
    }
}
#[composable]
fn NativeWindowPersistence(peer_windows: WinampPeerWindowStates) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let last_saved = cranpose_core::remember(|| None::<SavedWinampWindowConfig>);
        cranpose_core::SideEffect(move || {
            let config = SavedWinampWindowConfig::from_states(peer_windows);
            last_saved.update(|last| {
                if last.as_ref() != Some(&config) {
                    save_window_config_background(config);
                    *last = Some(config);
                }
            });
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = peer_windows;
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn apply_saved_window_config(
    peer_windows: WinampPeerWindowStates,
    config: SavedWinampWindowConfig,
) {
    let stack = config.stack.size.unwrap_or_else(|| {
        Size::new(
            MAIN_WIDTH,
            config
                .playlist
                .size
                .map_or(PLAYLIST_HEIGHT, |size| size.height),
        )
    });
    peer_windows.stack.set(stack_size::valid(stack));
    if let Some(position) = config.main.position {
        peer_windows.main.set_position(Some(position));
    }
    if let Some(position) = config.equalizer.position {
        peer_windows.equalizer.set_position(Some(position));
    }
    if let Some(position) = config.playlist.position {
        peer_windows.playlist.set_position(Some(position));
    }
    if let Some(size) = config.playlist.size {
        let size = clamp_playlist_window_size(size);
        let scale = peer_windows.scale.get_non_reactive();
        peer_windows
            .playlist
            .set_size(Size::new(size.width * scale, size.height * scale));
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn clamp_playlist_window_size(size: Size) -> Size {
    playlist_size::classic(size)
}
#[cfg(not(target_arch = "wasm32"))]
fn serialize_window_config(config: SavedWinampWindowConfig) -> String {
    let mut lines = Vec::new();
    push_window_config_lines(&mut lines, "main", config.main);
    push_window_config_lines(&mut lines, "equalizer", config.equalizer);
    push_window_config_lines(&mut lines, "playlist", config.playlist);
    push_window_config_lines(&mut lines, "stack", config.stack);
    lines.join("\n") + "\n"
}
#[cfg(not(target_arch = "wasm32"))]
fn push_window_config_lines(lines: &mut Vec<String>, name: &str, config: SavedWindowConfig) {
    if let Some(position) = config.position {
        lines.push(format!("{name}.x={:.3}", position.x));
        lines.push(format!("{name}.y={:.3}", position.y));
    }
    if let Some(size) = config.size {
        lines.push(format!("{name}.width={:.3}", size.width));
        lines.push(format!("{name}.height={:.3}", size.height));
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn parse_window_config(input: &str) -> SavedWinampWindowConfig {
    let mut config = SavedWinampWindowConfig::default();
    for line in input.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Ok(value) = value.trim().parse::<f32>() else {
            continue;
        };
        apply_window_config_value(&mut config, key.trim(), value);
    }
    config
}
#[cfg(not(target_arch = "wasm32"))]
fn apply_window_config_value(config: &mut SavedWinampWindowConfig, key: &str, value: f32) {
    let Some((window, field)) = key.split_once('.') else {
        return;
    };
    let Some(target) = saved_window_mut(config, window) else {
        return;
    };
    match field {
        "x" => target.position.get_or_insert(Point::ZERO).x = value,
        "y" => target.position.get_or_insert(Point::ZERO).y = value,
        "width" => target.size.get_or_insert(Size::ZERO).width = value,
        "height" => target.size.get_or_insert(Size::ZERO).height = value,
        _ => {}
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn saved_window_mut<'a>(
    config: &'a mut SavedWinampWindowConfig,
    window: &str,
) -> Option<&'a mut SavedWindowConfig> {
    match window {
        "main" => Some(&mut config.main),
        "equalizer" => Some(&mut config.equalizer),
        "playlist" => Some(&mut config.playlist),
        "stack" => Some(&mut config.stack),
        _ => None,
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn load_saved_window_config() -> Option<SavedWinampWindowConfig> {
    std::fs::read_to_string(window_config_path())
        .ok()
        .map(|text| parse_window_config(&text))
}
#[cfg(not(target_arch = "wasm32"))]
fn save_window_config(config: SavedWinampWindowConfig) -> Result<(), String> {
    let path = window_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    }
    std::fs::write(&path, serialize_window_config(config))
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}
#[cfg(not(target_arch = "wasm32"))]
fn save_window_config_background(config: SavedWinampWindowConfig) {
    launch_blocking(
        move || {
            let _ = save_window_config(config);
        },
        |_| {},
    );
}
#[cfg(not(target_arch = "wasm32"))]
fn window_config_path() -> std::path::PathBuf {
    app_config_dir().join("windows.conf")
}
#[cfg(not(target_arch = "wasm32"))]
fn app_config_dir() -> std::path::PathBuf {
    cranpose::application_directories()
        .map(|directories| directories.config)
        .unwrap_or_else(|_| std::env::temp_dir().join("cranamp-config"))
}
fn default_main_position() -> Point {
    WINAMP_DEFAULT_SCREEN_POSITION
}
fn default_equalizer_position() -> Point {
    Point::new(
        WINAMP_DEFAULT_SCREEN_POSITION.x,
        WINAMP_DEFAULT_SCREEN_POSITION.y + MAIN_HEIGHT,
    )
}
fn default_playlist_position() -> Point {
    Point::new(
        WINAMP_DEFAULT_SCREEN_POSITION.x,
        WINAMP_DEFAULT_SCREEN_POSITION.y + MAIN_HEIGHT + EQ_HEIGHT,
    )
}
fn default_settings_position() -> Point {
    Point::new(
        WINAMP_DEFAULT_SCREEN_POSITION.x + MAIN_WIDTH + 16.0,
        WINAMP_DEFAULT_SCREEN_POSITION.y,
    )
}
fn native_winamp_windows_available() -> bool {
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    {
        std::env::var_os("CRANPOSE_WINAMP_INLINE").is_none()
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
    {
        false
    }
}
fn base_winamp_window_config(placement: WinampWindowPlacement) -> WindowConfig {
    let state_size = placement.state.size();
    let config = WindowConfig::borderless(placement.title, state_size.width, state_size.height);
    let config = match placement.initial_position {
        WinampInitialWindowPosition::Host(position) => config.with_host_window_position(
            snap_to_pixel(position.x + WINAMP_NATIVE_HOST_OFFSET_X),
            snap_to_pixel(position.y + WINAMP_NATIVE_HOST_OFFSET_Y),
        ),
        WinampInitialWindowPosition::Screen(position) => {
            config.with_position(snap_to_pixel(position.x), snap_to_pixel(position.y))
        }
    };
    config
        .with_transparent(true)
        .with_resizable(false)
        .with_visible(true)
}
fn winamp_window_config(placement: WinampWindowPlacement) -> WindowConfig {
    let state = placement.state;
    base_winamp_window_config(placement).with_state(state)
}
fn winamp_window_modifier(
    width: f32,
    height: f32,
    scale: f32,
    drag_target: WinampDragTarget,
) -> Modifier {
    let bounds = pixel_grid::rect(0., 0., width, height, scale);
    let modifier = Modifier::empty().size_points(bounds.width, bounds.height);
    match drag_target {
        WinampDragTarget::Inline(drag) => {
            let position = drag.position().get();
            modifier.offset(snap_to_pixel(position.x), snap_to_pixel(position.y))
        }
        WinampDragTarget::Fixed(position) => {
            modifier.offset(scaled(position.x, scale), scaled(position.y, scale))
        }
        #[cfg(target_os = "android")]
        WinampDragTarget::AndroidHost { position, .. } => {
            modifier.offset(scaled(position.x, scale), scaled(position.y, scale))
        }
        WinampDragTarget::Native | WinampDragTarget::Dockable { .. } => modifier,
        WinampDragTarget::Tearable { offset, .. } => {
            modifier.offset(scaled(offset.x, scale), scaled(offset.y, scale))
        }
    }
}
fn skin_corner_color(skin: &WinampSkin) -> Color {
    let pixel = &skin.main.pixels()[..4];
    Color(
        pixel[0] as f32 / 255.,
        pixel[1] as f32 / 255.,
        pixel[2] as f32 / 255.,
        1.,
    )
}
fn ui_scale() -> f32 {
    1.0
}
fn snap_to_pixel(value: f32) -> f32 {
    let density = current_density();
    if density > 0.0 {
        (value * density).round() / density
    } else {
        value.round()
    }
}
fn scaled(value: f32, scale: f32) -> f32 {
    snap_to_pixel(value * scale)
}
fn clamp01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}
fn slider_thumb_x(value: f32, bar_width: f32, knob_width: f32) -> f32 {
    (clamp01(value) * (bar_width - knob_width)).round()
}
fn slider_frame(value: f32, frames: u32) -> u32 {
    if frames <= 1 {
        return 0;
    }
    let max_index = frames - 1;
    (clamp01(value) * max_index as f32).round() as u32
}
fn eq_slider_bg_rect(value: f32) -> SpriteRect {
    let frame = slider_frame(value, EQ_SLIDER_BG_FRAMES);
    let row = (frame / EQ_SLIDER_BG_FRAMES_PER_ROW) as usize;
    let column = frame % EQ_SLIDER_BG_FRAMES_PER_ROW;
    (
        EQ_SLIDER_BG.0 + EQ_SLIDER_BG_STRIDE * column as f32,
        EQ_SLIDER_BG_ROW_Y[row.min(EQ_SLIDER_BG_ROW_Y.len() - 1)],
        EQ_SLIDER_BG.2,
        EQ_SLIDER_BG.3,
    )
}
fn vertical_slider_thumb_y(value: f32, track_height: f32, knob_height: f32) -> f32 {
    ((1.0 - clamp01(value)) * (track_height - knob_height)).round()
}
fn vertical_slider_thumb_y_down(value: f32, track_height: f32, knob_height: f32) -> f32 {
    (clamp01(value) * (track_height - knob_height)).round()
}
fn time_digits(elapsed_seconds: f32) -> [u8; 4] {
    let seconds = elapsed_seconds.max(0.0).round() as u32;
    let minutes = (seconds / 60) % 100;
    let remainder = seconds % 60;
    [
        ((minutes / 10) % 10) as u8,
        (minutes % 10) as u8,
        (remainder / 10) as u8,
        (remainder % 10) as u8,
    ]
}
#[cfg(test)]
#[path = "../../test/unit/winamp/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../test/common/mod.rs"]
mod test_common;

#[cfg(test)]
#[path = "../../test/unit/winamp/dock_tests.rs"]
mod dock_tests;

#[cfg(test)]
#[path = "../../test/unit/winamp/playlist_text.rs"]
mod playlist_text_tests;

#[cfg(test)]
#[path = "../../test/unit/winamp/playlist_scroll.rs"]
mod playlist_scroll_tests;
