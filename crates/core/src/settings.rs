use crate::shortcut::{self, Shortcut};
use crate::tiles::{self, Tile};
use crate::toast::Pop;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge { #[default] Bottom, Left, Right }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode { #[default] Auto, Light, Dark }

/// When the dock leaves the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hide {
    /// It keeps its place, and other windows end beside it.
    #[default] Never,
    /// Only while a window is where the dock would be.
    Covered,
    Always,
}
/// Earlier test versions only knew yes and no.
impl<'de> Deserialize<'de> for Hide {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Any { Old(bool), New(String) }
        Ok(match Any::deserialize(d)? { Any::Old(true) => Self::Always, Any::New(s) if s == "always" => Self::Always, Any::New(s) if s == "covered" => Self::Covered, _ => Self::Never })
    }
}

/// Where web searches go. Nothing is sent until the user picks one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine { #[default] Google, Bing, DuckDuckGo }
impl Engine {
    pub fn address(self) -> &'static str {
        match self { Self::Google => "https://www.google.com/search?q=", Self::Bing => "https://www.bing.com/search?q=", Self::DuckDuckGo => "https://duckduckgo.com/?q=" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    /// The first-run questions have been answered or skipped.
    pub welcomed: bool,
    /// Set the Windows taskbar to auto-hide while we run. Off until the user agrees.
    pub hide_taskbar: bool,
    /// The `id` of a theme. One that this version doesn't know counts as the first.
    pub theme: String,
    pub mode: Mode,
    /// "#RRGGBB", "windows" to follow the Windows accent colour, or "wallpaper". Nothing means the theme's own.
    pub accent: Option<String>,
    /// Show the theme's wallpaper while we run. Off until the user agrees.
    pub wallpaper: bool,
    /// Prepare a report when we crash. The user reads it and sends it, or not.
    pub crash_reports: bool,
    pub dock: Dock,
    pub bar: Bar,
    pub launcher: Launcher,
    pub control_center: ControlCenter,
    pub overview: Overview,
    pub start: Start,
    pub notch: Notch,
    pub ambient: Ambient,
    pub companion: Companion,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock { pub enabled: bool, pub edge: Edge, pub size: f32, pub magnify: bool, #[serde(alias = "auto_hide")] pub hide: Hide, pub previews: bool, /** Every icon on the same rounded tile. */ pub tiles: bool, /** While the Windows taskbar is hidden, a button for the apps that have an icon there. */ #[serde(alias = "taskbar")] pub background: bool }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar { pub enabled: bool, pub all_monitors: bool, pub now_playing: bool, /** Away until the pointer touches the top edge, so apps get the whole screen. */ pub hide: bool }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launcher { pub enabled: bool, pub shortcut: String, pub files: bool, /** On all drives, from a list of our own. Otherwise only what Windows has in its index. */ pub everywhere: bool, /** Before anything is typed, list what was opened last. */ pub recent: bool, pub engine: Engine }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlCenter { pub enabled: bool, /** Show notifications in it and on the bar. Off until the user agrees. */ pub notifications: bool, /** Whether a new one also comes as a card at the top. */ pub pop: Pop, /** In the user's order. */ #[serde(deserialize_with = "tiles::read")] pub tiles: Vec<Tile> }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overview { pub enabled: bool }

/// The panel with all apps, and the button for it in the dock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start { pub enabled: bool, /** Files that were opened lately, as Windows keeps them. */ pub files: bool }

/// The shape at the top edge. It is hidden while it has nothing to show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notch { pub enabled: bool, /** Claude Code says when it waits, and can be answered. Only when the user connected it. */ pub agents: bool, /** The same for Codex. */ pub codex: bool, /** Keeps the texts that are copied, in memory. Only when the user wants it. */ pub clips: bool, /** The focus timer makes a sound when it ends. */ pub sound: bool, /** New screenshots appear in it. */ pub shots: bool, /** So do new downloads. */ pub downloads: bool, /** How much of the plan Claude Code has used, for which it gets a status line. Only when the user wants it. */ pub limits: bool, /** A pill below the edge instead of a shape that hangs from it. */ pub floating: bool, /** Resting on it is enough to open it. */ pub hover: bool, /** It says for a moment when the battery or the headphones change. */ pub news: bool, /** Leaves it out of screenshots and screen sharing. */ pub private: bool, /** Where the user put its middle, from 0 at the left end of the edge to 1. Nothing means the middle of the screen. */ pub at: Option<f32> }

/// How the ambient screen is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout { /** The wallpaper with a large clock and one line. */ #[default] Scene, /** With a card for each widget. */ Board, /** Nearly black. */ Night }

/// What is shown while nobody uses the PC. Off until the user wants it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ambient {
    pub enabled: bool, /** In minutes. */ pub after: u32, pub layout: Layout, /** The dark layout late in the evening. */ pub night: bool,
    /// Only while the PC is plugged in.
    pub plugged: bool,
    /// Windows doesn't turn the screen off meanwhile, as long as the PC is plugged in.
    pub awake: bool,
    pub battery: bool, pub music: bool, pub tasks: bool, pub calendar: bool, pub timer: bool, pub agents: bool,
}

/// Who the companion is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Friend { #[default] Drop, Cat, Ghost, Robot }

/// Lives at the bottom of the screen and reacts to what happens. Off until the user wants it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Companion { pub enabled: bool, pub who: Friend, /** How far along the screen it stands, from 0 to 1. Nothing means its own place. */ pub at: Option<f32>, /** It says something now and then. */ pub speaks: bool }

pub const VERSION: u32 = 1;
pub const WINDOWS_ACCENT: &str = "windows";
/// The main colour of the wallpaper, which the glass then takes a little of too.
pub const WALL_ACCENT: &str = "wallpaper";

impl Default for Settings {
    fn default() -> Self { Self { version: VERSION, welcomed: false, hide_taskbar: false, theme: "adwaita".into(), mode: Mode::Auto, accent: None, wallpaper: false, crash_reports: false, dock: Dock::default(), bar: Bar::default(), launcher: Launcher::default(), control_center: ControlCenter::default(), overview: Overview::default(), start: Start::default(), notch: Notch::default(), ambient: Ambient::default(), companion: Companion::default() } }
}
impl Default for Dock { fn default() -> Self { Self { enabled: true, edge: Edge::Bottom, size: 48., magnify: false, hide: Hide::Covered, previews: true, tiles: false, background: true } } }
impl Default for Bar { fn default() -> Self { Self { enabled: true, all_monitors: true, now_playing: true, hide: false } } }
impl Default for ControlCenter { fn default() -> Self { Self { enabled: true, notifications: false, pop: Pop::Calm, tiles: Tile::usual() } } }
impl ControlCenter { pub fn listens(&self) -> bool { self.enabled && self.notifications } }
impl Default for Start { fn default() -> Self { Self { enabled: true, files: true } } }
impl Default for Notch { fn default() -> Self { Self { enabled: false, agents: false, codex: false, clips: false, sound: true, shots: true, downloads: true, limits: false, floating: false, hover: true, news: true, private: false, at: None } } }
impl Default for Ambient { fn default() -> Self { Self { enabled: false, after: 3, layout: Layout::Scene, night: false, plugged: false, awake: false, battery: true, music: true, tasks: true, calendar: true, timer: true, agents: true } } }
impl Default for Companion { fn default() -> Self { Self { enabled: false, who: Friend::Drop, at: None, speaks: true } } }
impl Default for Overview { fn default() -> Self { Self { enabled: true } } }
impl Default for Launcher { fn default() -> Self { Self { enabled: true, shortcut: shortcut::DEFAULT.into(), files: true, everywhere: true, recent: true, engine: Engine::Google } } }

impl Settings {
    /// Brings hand-edited or damaged values back into their allowed range.
    pub fn tidy(mut self) -> Self {
        self.version = VERSION;
        self.dock.size = if self.dock.size.is_finite() { self.dock.size.clamp(32., 72.) } else { 48. };
        self.control_center.tiles = tiles::tidy(&self.control_center.tiles);
        self.notch.at = self.notch.at.filter(|a| a.is_finite()).map(|a| a.clamp(0., 1.));
        self.ambient.after = self.ambient.after.clamp(1, 120);
        self.companion.at = self.companion.at.filter(|a| a.is_finite()).map(|a| a.clamp(0., 1.));
        // With everything off there would be nothing left to turn it on with.
        if !self.bar.enabled && !self.launcher.enabled { self.dock.enabled = true }
        self.launcher.shortcut = Shortcut::parse(&self.launcher.shortcut).map_or_else(|| shortcut::DEFAULT.into(), |s| s.to_string());
        if self.accent.as_deref().is_some_and(|a| ![WINDOWS_ACCENT, WALL_ACCENT].contains(&a) && parse_color(a).is_none()) { self.accent = None }
        self
    }
}

pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() { return None }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_fields_use_defaults() {
        let s: Settings = toml::from_str("[dock]\nedge = \"left\"").unwrap();
        assert_eq!(s.dock.edge, Edge::Left);
        assert!(!s.dock.magnify && s.bar.enabled && !s.bar.hide && s.control_center.enabled && !s.control_center.notifications && s.overview.enabled && s.start.enabled && s.start.files && s.launcher.recent && s.launcher.everywhere && s.dock.background && !s.notch.enabled && s.notch.hover && !s.notch.private && !s.hide_taskbar && !s.crash_reports && !s.ambient.enabled && !s.companion.enabled);
    }
    #[test]
    fn hiding_reads_old_and_new_words() {
        let of = |s: &str| toml::from_str::<Settings>(&format!("[dock]\n{s}")).unwrap().dock.hide;
        assert_eq!([of("auto_hide = true"), of("auto_hide = false"), of("hide = \"covered\""), of("hide = \"always\""), of("hide = \"what\""), of("")], [Hide::Always, Hide::Never, Hide::Covered, Hide::Always, Hide::Never, Hide::Covered]);
        let mut s = Settings::default();
        s.dock.hide = Hide::Covered;
        assert_eq!(toml::from_str::<Settings>(&toml::to_string(&s).unwrap()).unwrap(), s);
    }
    #[test]
    fn tiles_from_another_version_are_skipped() {
        let of = |s: &str| toml::from_str::<Settings>(s).unwrap().tidy().control_center.tiles;
        assert_eq!(of("[control_center]\ntiles = [\"lock\", \"teleport\", \"wifi\", \"lock\"]"), [Tile::Lock, Tile::Wifi]);
        assert_eq!((of("[control_center]\ntiles = []"), of("")), (vec![], Tile::usual()));
    }
    #[test]
    fn round_trip() {
        let mut s = Settings { accent: Some("#0B7A75".into()), ..Default::default() };
        s.notch.at = Some(0.3);
        (s.ambient.layout, s.companion.who, s.companion.at) = (Layout::Board, Friend::Robot, Some(0.5));
        assert_eq!(toml::from_str::<Settings>(&toml::to_string(&s).unwrap()).unwrap(), s);
    }
    #[test]
    fn bad_values_are_repaired() {
        let s: Settings = toml::from_str("accent = \"#ééé\"\n[dock]\nsize = 900.0").unwrap();
        let s = s.tidy();
        for a in [WINDOWS_ACCENT, WALL_ACCENT] { assert_eq!(Settings { accent: Some(a.into()), ..Default::default() }.tidy().accent.as_deref(), Some(a)) }
        let mut off = Settings::default();
        (off.dock.enabled, off.bar.enabled) = (false, false);
        off.launcher.shortcut = "Banana".into();
        assert!(!off.clone().tidy().dock.enabled && off.clone().tidy().launcher.shortcut == "Alt+Space");
        off.launcher.enabled = false;
        assert!(off.tidy().dock.enabled);
        assert_eq!((s.dock.size, s.accent), (72., None));
        let s = toml::from_str::<Settings>("[ambient]\nafter = 0\n[companion]\nat = nan").unwrap().tidy();
        assert_eq!((s.ambient.after, s.companion.at), (1, None));
        let at = |s: &str| toml::from_str::<Settings>(&format!("[notch]\n{s}")).unwrap().tidy().notch.at;
        assert_eq!([at(""), at("at = 0.25"), at("at = 7.0"), at("at = -1.0"), at("at = nan")], [None, Some(0.25), Some(1.), Some(0.), None]);
    }
}
