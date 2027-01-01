//! Starts the enabled pieces, passes events to them, and puts the desktop back on exit.
//!
//!   shell-layer                run, or show the settings of the copy that is already running
//!   shell-layer --quit         ask the running copy to exit
//!   shell-layer --close              the same, and wait until it is gone. The setup uses this before an update
//!   shell-layer --uninstall          exit, put everything back that we changed, and delete what we stored
//!   shell-layer --data <dir>   keep settings somewhere else, for testing
//!   shell-layer --split        treat the screen as two monitors with different scaling, for testing
//!   shell-layer --look <list>  pretend Windows uses `contrast` and/or `still` (no animations), for testing
//!   shell-layer --no-setup     skip the first-run questions, for testing
//!   shell-layer --only <text>  show only windows whose title starts with this in the overview, for testing
//!   shell-layer --crash <how>  crash after starting, by `panic` or `fault`, for testing
//!   shell-layer --agent-hook   what Claude Code starts to tell the running copy what it does, and Codex with `codex` after it
//!   shell-layer --startup      what Windows starts at signing in. Does nothing if the user turned that off, or a copy runs
//!   shell-layer --timing       log how long each step of starting took
#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]
mod helpers;
mod leave;

use bar::Bar;
use control_center::{ControlCenter, Place, View};
use dock::Dock;
use launcher::Launcher;
use notch::Notch;
use ambient::Ambient;
use companion::Companion;
use overview::Overview;
use platform::finder::Finder;
use platform::shell::{Guard, Monitor, Native, StartWatch, Watcher, give_to, here, native, taskbar};
use platform::notes::{Listener, Note, Notes};
use platform::status::Watch;
use platform::window::{WinKey, above_tab, ask_for_settings, ask_to_quit, drop_hotkey, forget_windows_key, hotkey, last_pressed, timer, windows_key_pressed};
use platform::worker::{Job, Worker};
use platform::{Event, Rect, Result, WinId, clipboard, crash, gfx::Gfx, notice, startup};
use serde::{Deserialize, Serialize};
use platform::wallpaper::{self, Ask, Wall};
use settings::{Known, Page, Start};
use shell_core::winkey::is_start;
use shell_core::{agents::{Agent, Link, Links}, apps::{App, Handle}, commands::Command, layout::ask_again, product, runs::Runs, search::History, settings::{Mode, Settings, WALL_ACCENT}, shortcut::Shortcut, store};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc, sync::atomic::{AtomicBool, Ordering}};
use ui::Theme;

/// These work with Ctrl+Alt.
const FIXED: [(i32, char); 5] = [(dock::HOTKEY, 'D'), (bar::HOTKEY, 'B'), (control_center::HOTKEY, 'C'), (overview::HOTKEY, 'W'), (notch::HOTKEY, 'N')];
const TIMER_WINDOWS: usize = 1;
const TIMER_REBUILD: usize = 2;
const TIMER_RESERVE: usize = 3;
const TIMER_SEARCH: usize = 5;
const TIMER_EDGE: usize = 6;
/// Looks once whether the taskbar that the user asked for has come. It starts to within a tenth of a second.
const TIMER_TASKBAR: usize = 7;
/// Nothing was drawn for five seconds. Fires once, and only after something was drawn.
const TIMER_REST: usize = 8;

/// The licences of the parts others wrote. Made by tools/make-licences.ps1.
const LICENCES: &str = include_str!("../licences.txt");
/// Written at a crash, and renamed once the user was told about it.
const CRASHED: &str = "crash.txt";
const LAST_CRASH: &str = "last-crash.txt";
const WALL_COLOUR: &str = "wallpaper-colour.toml";
/// Whether the user wants crash reports. The crash may happen on any thread.
static REPORTS: AtomicBool = AtomicBool::new(false);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Pins { pins: Vec<App>, chosen: bool }

/// The wallpaper's main colour when last seen, so starting doesn't show another one first.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct WallColour { colour: Option<platform::theme::Rgb> }

/// The last list of installed apps, because Windows can take ten seconds to make one.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Installed { apps: Vec<App> }

/// The taskbar state to return to. On disk, so a crash can't lose it.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Original { auto_hide: Option<bool> }

struct Taskbar { file: PathBuf, original: Original }
impl Taskbar {
    fn new(dir: &Path) -> Self { let file = dir.join("restore.toml"); Self { original: store::load(&file), file } }
    fn hide(&mut self, on: bool) {
        if !on { return self.restore() }
        // Right after signing in there may be none yet, and nothing to note about it. It says when it comes.
        if !taskbar::there() || !taskbar::at_bottom() { return }
        if self.original.auto_hide.is_none() {
            self.original.auto_hide = Some(taskbar::auto_hides());
            // Without a saved state we couldn't undo the change later, so leave the taskbar alone.
            if store::save(&self.file, &self.original).is_err() { self.original.auto_hide = None; return }
        }
        taskbar::set_auto_hide(true);
    }
    fn restore(&mut self) {
        if let Some(was) = self.original.auto_hide.take() { taskbar::set_auto_hide(was); let _ = std::fs::remove_file(&self.file); }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The agent waits for this one, so it does nothing else.
    if args.first().is_some_and(|a| a == shell_core::agents::FLAG) { return platform::agents::hook(Agent::from_word(args.get(1).map(String::as_str))) }
    if args.first().is_some_and(|a| a == shell_core::agents::LINE) { return platform::agents::status_line() }
    if by_windows() && !starts_with_windows() { return }
    if args.iter().any(|a| a == "--quit") { std::process::exit(!ask_to_quit() as i32) }
    if args.iter().any(|a| a == "--close") { std::process::exit(!platform::window::close_running() as i32) }
    let dir = args.iter().position(|a| a == "--data").and_then(|i| args.get(i + 1)).map(PathBuf::from)
        .or_else(platform::package::folder)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("ShellLayer"))).unwrap_or_else(|| PathBuf::from("."));
    // Before anything is written there.
    if args.iter().any(|a| a == "--uninstall") { std::process::exit(leave::undo(&dir)) }
    let log = dir.join("logs").join("shell.log");
    let note = { let log = log.clone(); move |s: &str| {
        let _ = std::fs::create_dir_all(log.parent().unwrap());
        if std::fs::metadata(&log).is_ok_and(|m| m.len() > 1_000_000) { let _ = std::fs::rename(&log, log.with_extension("old")); }
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(&log).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{s}\n").as_bytes()));
    } };
    {
        let (note, file) = (note.clone(), dir.join(CRASHED));
        let first = AtomicBool::new(true);
        let crashed = move |message: &str, place: Option<(&str, u32)>, stack: Vec<String>| {
            let r = shell_core::crash::report(product::VERSION, &platform::system::windows(), message, place, &stack);
            note(&format!("crash: {r}"));
            // One crash often causes another, which says less.
            if first.swap(false, Ordering::Relaxed) && REPORTS.load(Ordering::Relaxed) { let _ = std::fs::write(&file, r); }
        };
        let (crashed, other) = { let c = std::sync::Arc::new(crashed); (c.clone(), c) };
        std::panic::set_hook(Box::new(move |p| crashed(p.payload_as_str().unwrap_or("panic"), p.location().map(|l| (l.file(), l.line())), crash::stack())));
        crash::watch(move |what, stack| other(what, None, stack));
    }
    if let Err(e) = run(&dir, &note) { note(&format!("stopped: {e}")); std::process::exit(1) }
}

fn argument(name: &str) -> Option<String> { std::env::args().skip_while(|a| a != name).nth(1) }

/// What the user chose in Windows, plus anything `--look` asks for.
fn look() -> platform::theme::System {
    let mut s = platform::theme::read();
    let asked = argument("--look").unwrap_or_default();
    if asked.contains("contrast") { s.contrast = Some([[0, 0, 0], [255, 255, 255], [26, 235, 255], [0, 0, 0]]) }
    if asked.contains("still") { s.animations = false }
    if asked.contains("solid") { s.transparency = false }
    s
}

fn monitors() -> Vec<Monitor> {
    let all = platform::shell::monitors();
    if !std::env::args().any(|a| a == "--split") { return all }
    all.into_iter().take(1).flat_map(|m| {
        let half = m.rect.left + m.rect.width() / 2;
        let part = |l, r, scale, primary| Monitor { rect: Rect::new(l, m.rect.top, r, m.rect.bottom), free: Rect::new(l.max(m.free.left), m.free.top, r.min(m.free.right), m.free.bottom), work: Rect::new(l, m.work.top, r, m.work.bottom), scale, primary };
        [part(m.rect.left, half, m.scale, true), part(half, m.rect.right, m.scale * 1.4, false)]
    }).collect()
}

/// What opens once Windows' own Start or Search is gone.
#[derive(Clone, Copy)]
enum Instead { /** With the keyboard on something or not. */ Start(bool), Search, Nothing }

/// Why a copy from the Microsoft Store exits for good. The other kind has an uninstaller, which starts `leave.rs`.
#[derive(Clone, Copy, PartialEq)]
enum Leaving { /** Windows is removing it already. */ Now, /** The user asked for it in our settings. */ Asked }

/// Everything on screen, and what is needed to build it.
struct Shell<'a> {
    g: Rc<Gfx>,
    worker: Worker,
    watch: Watch,
    listener: Listener,
    /// The notifications when last seen, for a bar or panel that comes later.
    notes: Notes,
    control: WinId,
    system: platform::theme::System,
    screens: Vec<Monitor>,
    set: Settings,
    pins: Pins,
    dock: Option<Dock>,
    bar: Option<Bar>,
    panel: Option<ControlCenter>,
    overview: Option<Overview>,
    ambient: Option<Ambient>,
    companion: Option<Companion>,
    launcher: Option<Launcher>,
    notch: Option<Notch>,
    /// How things stand with Claude Code and Codex.
    links: Links,
    start: Option<start::Start>,
    finder: Finder,
    /// None if this Windows can't tell. Its own Start then stays.
    start_watch: Option<StartWatch>,
    instead: Option<Instead>,
    /// Held while the Windows key opens our Start, so that Windows' own stays closed. None if another app has the key.
    win_key: Option<WinKey>,
    /// The user is choosing a shortcut in Settings, which may include the Windows key.
    recording: bool,
    /// The user asked for the Windows taskbar, and hasn't gone back to an app since.
    taskbar_asked: bool,
    /// How often we asked Windows for it since then.
    asks: u32,
    window: Option<settings::Window>,
    dir: PathBuf,
    /// Why the launcher's shortcut doesn't work, if it doesn't.
    problem: String,
    /// Keeps the hidden taskbar from sliding in.
    guard: Guard,
    /// The Windows taskbar was at the bottom when last seen.
    low: bool,
    /// The app kept crashing, so nothing but Settings is shown.
    safe: bool,
    /// A slideshow or something else that we couldn't put back is on the desktop.
    fixed_wall: bool,
    /// Windows shows its hidden taskbar while an app flashes, when last seen.
    flashes: bool,
    note: &'a dyn Fn(&str),
}

impl Shell<'_> {
    /// Creates, updates or removes each piece to match the settings.
    fn build(&mut self) -> Result<()> {
        if self.safe {
            (self.bar, self.dock, self.panel, self.overview, self.launcher, self.notch, self.start) = (None, None, None, None, None, None, None);
            (self.ambient, self.companion) = (None, None);
            return self.refresh();
        }
        // Nothing would be left to turn it off with.
        if !self.set.notch.enabled && !self.set.control_center.enabled { platform::system::stay_awake(false) }
        let theme = Theme::new(&self.system, &self.set);
        let Some(main) = self.screens.first().copied() else { return Ok(()) };
        match (&mut self.bar, self.set.bar.enabled) {
            (Some(b), true) => b.update(theme.clone(), self.set.clone(), &self.screens)?,
            (None, true) => {
                let mut b = Bar::new(self.g.clone(), self.worker.clone(), self.watch.clone(), self.control, theme.clone(), self.set.clone(), &self.screens)?;
                b.handle(&Event::Notes(self.notes.clone()))?;
                self.bar = Some(b);
            }
            (_, false) => self.bar = None,
        }
        // After the bar, because it lies on it.
        let looks = notch::Looks { theme: theme.clone(), set: self.set.notch.clone(), bar: self.set.bar.enabled, links: self.links, monitor: main };
        match (&mut self.notch, self.set.notch.enabled) {
            (Some(n), true) => n.update(looks)?,
            (None, true) => self.notch = Some(Notch::new(self.g.clone(), self.worker.clone(), self.finder.clone(), self.watch.clone(), self.control, &self.dir, looks)?),
            (_, false) => self.notch = None,
        }
        self.beside()?;
        match (&mut self.dock, self.set.dock.enabled) {
            (Some(d), true) => d.update(theme, self.set.clone(), main)?,
            (None, true) => self.dock = Some(Dock::new(self.g.clone(), self.worker.clone(), self.control, theme, self.set.clone(), main, self.pins.pins.clone())?),
            (_, false) => self.dock = None,
        }
        match (&mut self.panel, self.set.control_center.enabled) {
            (Some(p), true) => p.update(Theme::new(&self.system, &self.set), self.set.control_center.tiles.clone(), &self.screens)?,
            (_, false) => self.panel = None,
            // Added once the rest is on screen, like the launcher.
            (None, true) => {}
        }
        match (&mut self.overview, self.set.overview.enabled) {
            (Some(o), true) => o.update(Theme::new(&self.system, &self.set), &self.screens),
            (_, false) => self.overview = None,
            (None, true) => {}
        }
        let (night, look) = self.night();
        match (&mut self.ambient, self.set.ambient.enabled) {
            (Some(a), true) => a.update(night, look, self.set.ambient.clone(), &self.screens),
            (_, false) => self.ambient = None,
            (None, true) => {}
        }
        match (&mut self.companion, self.set.companion.enabled) {
            (Some(c), true) => c.update(Theme::new(&self.system, &self.set), self.set.companion.clone(), self.set.notch.private, main)?,
            (_, false) => self.companion = None,
            (None, true) => {}
        }
        match (&mut self.launcher, self.set.launcher.enabled) {
            (Some(l), true) => l.update(Theme::new(&self.system, &self.set), self.set.clone(), &self.screens)?,
            (_, false) => self.launcher = None,
            // Added once the rest is on screen.
            (None, true) => {}
        }
        match (&mut self.start, self.set.start.enabled) {
            (Some(x), true) => x.update(Theme::new(&self.system, &self.set), self.set.clone())?,
            (_, false) => self.start = None,
            (None, true) => {}
        }
        self.refresh()?;
        self.worker.send(Job::ListWindows);
        timer(self.control, TIMER_RESERVE, 30);
        Ok(())
    }
    /// The dark side of the user's theme, for the ambient screen.
    fn night(&self) -> (Theme, &'static ui::look::Look) { let look = ui::themes::find(&self.set.theme); (Theme::of(look, &self.system, &Settings { mode: Mode::Dark, ..self.set.clone() }), look) }
    /// Keeps the closed notch clear of what the bar says at its sides.
    fn beside(&mut self) -> Result<()> { match (&self.bar, &mut self.notch) { (Some(b), Some(n)) => b.free().map_or(Ok(()), |f| n.beside(f)), _ => Ok(()) } }
    /// Shows the latest in the settings window, if it is open.
    fn refresh(&mut self) -> Result<()> {
        let known = self.known();
        match &mut self.window { Some(w) => w.update(Theme::new(&self.system, &self.set), self.set.clone(), known), None => Ok(()) }
    }
    fn known(&self) -> Known {
        let report = self.set.crash_reports.then(|| std::fs::read_to_string(self.dir.join(LAST_CRASH)).ok()).flatten();
        Known { screens_off: platform::idle::screens_off_after(), on_battery: !platform::idle::plugged_in(), store: platform::package::installed(), safe: self.safe, agents: self.links, aside: !taskbar::at_bottom(), flashes: self.flashes, above_tab: above_tab().map(|k| k.1), problem: self.problem.clone(), report, wall: self.fixed_wall.then_some("Your wallpaper changes by itself, so we couldn't put it back. Choose a picture in Windows first") }
    }
    /// The parts that can wait until the dock and bar are visible.
    fn finish(&mut self) -> Result<()> {
        if self.safe { return Ok(()) }
        self.reserve();
        let l = &self.set.launcher;
        self.finder.everywhere(&self.dir.join("index"), l.enabled && l.files && l.everywhere);
        if self.set.control_center.enabled && self.panel.is_none() {
            self.panel = Some(ControlCenter::new(self.g.clone(), self.worker.clone(), self.watch.clone(), self.listener.clone(), self.control, control_center::Shown { theme: Theme::new(&self.system, &self.set), notes: self.notes.clone(), tiles: self.set.control_center.tiles.clone() }));
        }
        if self.set.overview.enabled && self.overview.is_none() {
            self.overview = Some(Overview::new(self.g.clone(), self.worker.clone(), self.control, Theme::new(&self.system, &self.set), &self.screens));
        }
        if self.set.ambient.enabled && self.ambient.is_none() {
            let (night, look) = self.night();
            self.ambient = Some(Ambient::new(self.g.clone(), self.worker.clone(), self.watch.clone(), self.control, night, look, self.set.ambient.clone(), &self.screens));
        }
        if self.set.companion.enabled && self.companion.is_none() && let Some(main) = self.screens.first().copied() {
            self.companion = Some(Companion::new(self.g.clone(), self.watch.clone(), self.control, Theme::new(&self.system, &self.set), self.set.companion.clone(), self.set.notch.private, main)?);
        }
        if self.set.launcher.enabled && self.launcher.is_none() {
            let (apps, history) = (store::load::<Installed>(&self.dir.join("apps.toml")).apps, store::load::<History>(&self.dir.join("history.toml")));
            // It wants to know about the sound, which the others have heard already.
            self.watch.resend();
            self.launcher = Some(Launcher::new(self.g.clone(), self.worker.clone(), self.finder.clone(), self.control, Theme::new(&self.system, &self.set), self.set.clone(), &self.screens, apps, history)?);
        }
        if self.set.start.enabled && self.start.is_none() {
            let (apps, pins) = (store::load::<Installed>(&self.dir.join("apps.toml")).apps, store::load::<Pins>(&self.dir.join("start.toml")));
            self.start = Some(start::Start::new(self.g.clone(), self.worker.clone(), self.finder.clone(), self.control, Theme::new(&self.system, &self.set), self.set.clone(), &apps, pins.chosen.then_some(pins.pins)));
        }
        Ok(())
    }
    /// Reads notifications only while the user wants that and something shows them.
    fn listen(&self) { self.listener.watch(self.set.control_center.listens() && !self.safe) }
    /// What the wallpaper should be: ours in the current look, or the user's own.
    fn wallpaper(&self) -> Ask {
        let on = self.set.wallpaper && !self.safe;
        ui::themes::wallpaper(ui::themes::find(&self.set.theme), &self.dir, on.then(|| Theme::new(&self.system, &self.set).dark))
    }
    /// Finds the wallpaper's main colour, but only while the accent is taken from it.
    fn ask_colour(&self) { if self.set.accent.as_deref() == Some(WALL_ACCENT) && !self.safe { self.worker.send(Job::WallColour) } }
    /// Tells the user quietly about the last crash, but never during setup.
    fn remind(&mut self) {
        // Without a taskbar, Windows has no place for it.
        if self.safe || self.window.is_some() || !taskbar::there() { return }
        let crash = self.dir.join(CRASHED);
        if self.set.crash_reports && crash.exists() {
            let _ = std::fs::rename(crash, self.dir.join(LAST_CRASH));
            notice::show(self.control, &format!("{} had a problem", product::NAME), "Choose this to read the crash report. It is only sent if you send it.");
        }
    }
    /// Shows the licences of others from beside the program, or else from a copy we write.
    fn show_licences(&self) {
        let ours = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("licences.txt"))).filter(|p| p.exists());
        let file = ours.unwrap_or_else(|| { let f = self.dir.join("licences.txt"); let _ = std::fs::write(&f, LICENCES); f });
        self.worker.send(Job::Open(file.display().to_string()));
    }
    fn open(&mut self, start: Start) -> Result<()> {
        if let Some(w) = &mut self.window {
            w.show();
            return match start { Start::Page(p) if p != Page::General => w.go(p), _ => Ok(()) };
        }
        let (x, y) = here();
        // Look again, because the space for the dock and bar has changed since starting.
        let screens = monitors();
        let Some(m) = screens.iter().find(|m| m.rect.contains(x, y)).or(screens.first()).copied() else { return Ok(()) };
        self.window = Some(settings::Window::open(self.g.clone(), self.worker.clone(), self.control, Theme::new(&self.system, &self.set), self.set.clone(), m, start, self.known())?);
        self.worker.send(Job::Startup(None, testing()));
        if !self.set.wallpaper { self.worker.send(Job::Wallpaper(None)) }
        Ok(())
    }
    /// Asks for the shortcuts that can't be changed, and returns those that another app has.
    fn fixed_shortcuts(&self) -> Vec<String> {
        let mut all: Vec<_> = FIXED.into_iter().map(|(id, key)| (id, Shortcut { ctrl: true, alt: true, shift: false, win: false, key: key as u16 }, format!("Ctrl+Alt+{key}"))).collect();
        // Another app may have a use for these, so they are only taken for the overview.
        for id in [overview::NEXT, overview::PREVIOUS] { drop_hotkey(id) }
        if let Some((key, name)) = above_tab().filter(|_| self.set.overview.enabled) {
            for (id, shift) in [(overview::NEXT, false), (overview::PREVIOUS, true)] { all.push((id, Shortcut { ctrl: false, alt: true, shift, win: false, key }, format!("Alt+{}{name}", if shift { "Shift+" } else { "" }))) }
        }
        all.into_iter().filter(|(id, keys, _)| !hotkey(*id, *keys)).map(|x| x.2).collect()
    }
    /// Asks for the launcher's shortcut. If another app has it, goes back to `old`.
    fn take_shortcut(&mut self, old: Option<&str>) {
        self.problem.clear();
        if !self.set.launcher.enabled || self.safe { return drop_hotkey(launcher::HOTKEY) }
        let ask = |s: &str| Shortcut::parse(s).is_some_and(|s| hotkey(launcher::HOTKEY, s));
        let new = self.set.launcher.shortcut.clone();
        if ask(&new) { return }
        self.problem = match old.filter(|o| *o != new && ask(o)) {
            Some(o) => { self.set.launcher.shortcut = o.into(); format!("{new} is already in use, so {o} still opens the launcher.") }
            None => format!("{new} is already in use. Choose different keys."),
        };
    }
    fn save<T: Serialize>(&self, name: &str, value: &T) { if let Err(e) = store::save(&self.dir.join(name), value) { (self.note)(&format!("saving {name}: {e}")) } }
    fn reserve(&mut self) {
        // The bar goes first, so a dock on the left or right starts below it.
        if let Some(b) = &mut self.bar { b.reserve() }
        if let Some(d) = &mut self.dock { d.reserve() }
    }
    /// Whether the Windows taskbar is hidden because the user wanted that.
    fn taskbar_away(&self) -> bool { self.set.hide_taskbar && self.low && !self.safe }
    /// Opens Start beside its button in the dock, or closes it. Without a dock, it opens at the bottom.
    fn toggle_start(&mut self, keyboard: bool) -> Result<bool> {
        let (x, y) = here();
        let from_dock = self.dock.as_ref().and_then(Dock::start_place);
        let middle = || self.screens.iter().find(|m| m.rect.contains(x, y)).or(self.screens.first()).map(|m| (*m, ((m.free.left + m.free.right) / 2, m.free.bottom - (8. * m.scale) as i32), ui::menu::From::Above));
        let Some((monitor, at, from)) = from_dock.or_else(middle) else { return Ok(false) };
        let top = if self.bar.is_some() { bar::BELOW } else { 8. };
        // From here on, a press of it may be for Search.
        forget_windows_key();
        match &mut self.start { Some(x) => x.toggle(start::Place { monitor, top, at, from, keyboard }), None => Ok(false) }
    }
    /// Takes the Windows key while the taskbar is hidden and our Start can answer, or gives it back.
    fn take_windows_key(&mut self) {
        let on = self.taskbar_away() && (self.overview.is_some() || self.start.is_some()) && !self.recording;
        if on != self.win_key.is_some() { self.win_key = if on { WinKey::new(self.control) } else { None } }
    }
    /// While the taskbar is hidden, our Start and search open instead of Windows' own, and the taskbar gives the keyboard
    /// back. The Windows key alone doesn't get here, as [`WinKey`] keeps Start closed. Ctrl+Esc and Win+S do. Windows' own is closed
    /// first, and ours opens once that has happened.
    /// Windows gives Search the keyboard a moment before it says that it is really Start, so for Search we wait to be `sure`.
    fn replace_windows(&mut self, sure: bool) -> Result<()> {
        let seen = native();
        let theirs = matches!(seen, Some(Native::Start | Native::Search));
        if let Some(x) = &mut self.start { x.theirs(theirs) }
        if let Some(l) = &mut self.launcher { l.theirs(theirs) }
        let Some(seen) = seen else {
            if platform::apps::front().is_some() { self.taskbar_asked = false }
            return match self.instead.take() {
                Some(Instead::Start(keyboard)) => self.toggle_start(keyboard).map(|_| ()),
                Some(Instead::Search) => self.launcher.as_mut().map_or(Ok(()), |l| l.open_instead()),
                Some(Instead::Nothing) | None => Ok(()),
            };
        };
        // It didn't close in time, so it stays, and nothing may open later by surprise.
        if self.instead.is_some() { if sure { self.instead = None } return Ok(()) }
        if !self.taskbar_away() { return Ok(()) }
        let announced = self.start_watch.as_ref().is_some_and(|w| w.visible());
        let closed_ours = sure && self.start.as_ref().is_some_and(|x| x.is_open() || x.just_left());
        let seen = if seen == Native::Search && is_start(announced, closed_ours, self.win_key.is_some().then(windows_key_pressed)) { Native::Start } else { seen };
        match seen {
            Native::Search if !sure => timer(self.control, TIMER_SEARCH, 90),
            // Pressed again, it closes.
            Native::Start => if let Some(open) = self.start.as_mut().map(|x| x.is_open() || x.just_left()) {
                // Closed as if it had noticed by itself, because Windows may report its own once more.
                if open && let Some(x) = &mut self.start && x.is_open() { x.leave()?; x.theirs(true) }
                self.close_theirs(if open { Instead::Nothing } else { Instead::Start(false) });
            },
            Native::Search => if let Some(open) = self.launcher.as_mut().map(|l| l.is_open() || l.just_left()) {
                if open && let Some(l) = &mut self.launcher && l.is_open() { l.leave()?; l.theirs(true) }
                self.close_theirs(if open { Instead::Nothing } else { Instead::Search });
            },
            // Windows sometimes refuses. Then the taskbar keeps the keyboard until the user goes elsewhere.
            Native::Taskbar => if !self.taskbar_asked { give_to(self.back(), self.control) },
        }
        Ok(())
    }
    /// Shows the hidden taskbar, because the user asked for it.
    fn reveal(&mut self) {
        (self.taskbar_asked, self.asks) = (true, self.asks + 1);
        taskbar::reveal(self.control);
        timer(self.control, TIMER_TASKBAR, 400);
    }
    /// Asks once more if the taskbar has the keyboard but didn't slide in. Says whether it did.
    fn reveal_again(&mut self) -> bool {
        let shown = self.screens.iter().find(|m| m.primary).and_then(|m| taskbar::at(m.rect)).map(|t| t.0);
        let again = ask_again(native() == Some(Native::Taskbar), shown, self.asks);
        // It only comes when it gets the keyboard, so something else has to have it first.
        if again { give_to(self.back(), self.control); self.reveal() }
        again
    }
    /// The app from before Windows' own came up.
    fn back(&self) -> Handle { self.start.as_ref().map(|x| x.back()).or(self.launcher.as_ref().map(|l| l.back())).unwrap_or(0) }
    /// Closes Windows' own Start or Search, and remembers what to open after it.
    fn close_theirs(&mut self, then: Instead) {
        let start = self.start_watch.as_ref().is_some_and(|w| w.visible());
        // Search takes over 200 ms to go, sometimes over 300. Start is quick, and until the time is up a further press of its key does nothing.
        if platform::shell::dismiss(start) { self.instead = Some(then); timer(self.control, TIMER_SEARCH, if start { 300 } else { 1000 }) }
    }
    /// Covers the bottom edge while the taskbar is hidden there. A fullscreen app gets all of its screen.
    fn guard(&mut self) {
        let on = self.taskbar_away();
        let areas = self.screens.iter().filter(|_| on).map(|m| (m.rect, platform::apps::fullscreen_on(m.rect)));
        let r = self.guard.cover(areas);
        self.check("screen edge", r);
    }
    /// Opens the Control Center or another card below the bar, or closes it.
    fn toggle_panel(&mut self, view: View, monitor: Monitor, keyboard: bool, back: Handle, from: Option<i32>) {
        let top = if self.bar.is_some() { bar::BELOW } else { 8. };
        if let Some(p) = &mut self.panel { let r = p.toggle(Place { view, monitor, top, keyboard, back, from }); self.check("control center", r) }
    }
    /// Shows a new notification below the bar, on its side for them.
    fn pop(&mut self, monitor: Monitor, n: Note) {
        let top = if self.bar.is_some() { bar::BELOW } else { 8. };
        if let Some(p) = &mut self.panel { let r = p.pop(Place { view: View::Pop, monitor, top, keyboard: false, back: 0, from: None }, n); self.check("notification", r) }
    }
    /// Shows all open windows, or goes back to the one in front.
    fn toggle_overview(&mut self, keyboard: bool) {
        if let Some(o) = &mut self.overview { let r = o.toggle(here(), platform::apps::front().map_or(0, |f| f.0), keyboard); self.check("overview", r) }
    }
    /// Goes to the next window or the one before, for as long as Alt is held.
    fn step_overview(&mut self, by: isize) {
        if let Some(o) = &mut self.overview { let r = o.step(here(), platform::apps::front().map_or(0, |f| f.0), by); self.check("overview", r) }
    }
    fn check(&self, what: &str, r: Result<()>) { if let Err(e) = r { (self.note)(&format!("{what}: {e}")) } }
}

/// The setting for a dark or light look. Back to what Windows uses means following Windows again.
fn mode(dark: bool, windows: bool) -> Mode { if dark == windows { Mode::Auto } else if dark { Mode::Dark } else { Mode::Light } }

/// Lets every shortcut go.
fn release_shortcuts() { for id in FIXED.map(|f| f.0).into_iter().chain([launcher::HOTKEY, overview::NEXT, overview::PREVIOUS]) { drop_hotkey(id) } }

/// Tests keep their own settings, and must not change what starts with Windows.
fn testing() -> bool { std::env::args().any(|a| a == "--data") }
/// Windows started this copy, not the user.
fn by_windows() -> bool { std::env::args().any(|a| a == startup::FLAG) }
fn starts_with_windows() -> bool { startup::startup(None, testing()) == startup::Startup::On }

fn run(dir: &Path, note: &dyn Fn(&str)) -> Result<()> {
    let timing = std::env::args().any(|a| a == "--timing");
    let step = |s: &str| if timing { note(&format!("{:>5} ms {s}", platform::system::age())) };
    step("main");
    let setup = !std::env::args().any(|a| a == "--no-setup");
    let Some(session) = platform::window::start()? else { if setup && !by_windows() { ask_for_settings(); } return Ok(()) };
    let pins_file = dir.join("pins.toml");
    let mut set = store::load::<Settings>(&dir.join("settings.toml")).tidy();
    let links = Links { claude: helpers::look(Agent::Claude, set.notch.agents), codex: helpers::look(Agent::Codex, set.notch.codex), line: helpers::look_at_line(set.notch.limits) };
    // Only until the settings change, in case the file is back next time.
    set.notch.agents &= links.claude == Link::On;
    set.notch.codex &= links.codex == Link::On;
    set.notch.limits &= links.line == Link::On;
    let mut pins: Pins = store::load(&pins_file);
    if !pins.chosen { pins = Pins { pins: platform::apps::default_pins(), chosen: true }; let _ = store::save(&pins_file, &pins); }

    REPORTS.store(set.crash_reports, Ordering::Relaxed);

    let runs_file = dir.join("runs.toml");
    let mut runs: Runs = store::load(&runs_file);
    let safe = runs.begin(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let _ = store::save(&runs_file, &runs);
    let ended_well = { let f = runs_file.clone(); move || { let _ = std::fs::remove_file(&f); } };
    if safe { note("started in safe mode after three crashes") }

    let taskbar = Rc::new(RefCell::new(Taskbar::new(dir)));
    taskbar.borrow_mut().hide(set.hide_taskbar && !safe);
    { let (t, well) = (taskbar.clone(), ended_well.clone()); session.on_end(move || {
        // Windows also says this while we are putting it back already, as when it removes our package.
        let Ok(mut t) = t.try_borrow_mut() else { return };
        // If we come with Windows, the taskbar stays hidden, or it would be on screen until we are there. What it was is noted on the disk.
        // Not in a package: Windows ends it the same way before it removes it, and the note goes with it.
        if platform::package::installed() || !starts_with_windows() { t.restore() }
        well()
    }); }

    step("settings read");
    let g = Rc::new(Gfx::new()?);
    step("graphics ready");
    let mut s = Shell { g, worker: Worker::start(dir), watch: Watch::start(), listener: Listener::start(), notes: Notes::Off, control: session.id(), links, system: platform::theme::System { wall: store::load::<WallColour>(&dir.join(WALL_COLOUR)).colour, ..look() }, screens: monitors(), set, pins, dock: None, bar: None, panel: None, overview: None, ambient: None, companion: None, launcher: None, notch: None, start: None, finder: Finder::start(), start_watch: StartWatch::new().ok(), instead: None, win_key: None, recording: false, taskbar_asked: false, asks: 0, window: None, dir: dir.into(), problem: String::new(), guard: Guard::default(), safe, low: taskbar::at_bottom(), fixed_wall: false, flashes: taskbar::shows_flashing(), note };
    s.build()?;
    if s.set.control_center.listens() { s.listen() }
    step("on screen");
    let _windows = Watcher::new();
    let _removal = platform::package::watch();
    let mut leaving = None;
    if safe { s.open(Start::Page(Page::General))? } else {
        for keys in s.fixed_shortcuts() { note(&format!("{keys} is taken by another app")) }
        s.take_shortcut(None);
    }
    // Explorer shows the wallpaper, and may still be on its way when Windows starts us. Then it says when it is there.
    let mut early = !taskbar::there();
    // Also puts the user's own back if a crash left ours.
    if !early { s.worker.send(Job::Wallpaper(Some(s.wallpaper()))) }
    if early { step("before the desktop") }
    if !testing() { s.worker.send(Job::RenewStartup) }
    let mut break_down = argument("--crash");
    if !s.problem.is_empty() { note("the launcher's shortcut is taken by another app") }

    let (mut pressed, mut drawn) = (0, 0);
    let only = argument("--only");
    let mut ask = setup && !s.set.welcomed && !safe;
    platform::run(|e| {
        let mut rebuild = false;
        match &e {
            Event::Quit => return false,
            Event::Removing => { leaving = Some(Leaving::Now); return false }
            // Windows sends these in bursts. Wait for them to settle.
            Event::WindowsChanged => timer(session.id(), TIMER_WINDOWS, 80),
            Event::Timer(TIMER_WINDOWS) => s.worker.send(Job::ListWindows),
            Event::Timer(TIMER_RESERVE) => {
                let r = s.finish();
                s.check("launcher", r);
                step("space asked for");
                if std::mem::take(&mut ask) { let r = s.open(Start::Setup); s.check("setup", r) }
                s.remind();
                match break_down.take().as_deref() { Some("panic") => panic!("asked to crash, but not to tell `a secret`"), Some("fault") => crash::fault(), _ => {} }
            }
            Event::Wallpaper(w) => {
                s.fixed_wall = *w == Wall::Moving;
                // Theirs now, so it isn't ours to change.
                if *w != Wall::Fine && s.set.wallpaper { s.set.wallpaper = false; s.save("settings.toml", &s.set) }
                let r = s.refresh();
                s.check("settings", r);
                // Ours may be there now, or theirs again.
                s.ask_colour();
            }
            Event::WallColour(c) => if *c != s.system.wall {
                s.system.wall = *c;
                s.save(WALL_COLOUR, &WallColour { colour: *c });
                rebuild = s.set.accent.as_deref() == Some(WALL_ACCENT);
            },
            // The user may come back from the Windows page that our settings sent them to.
            Event::Foreground => if s.window.is_some() && std::mem::replace(&mut s.flashes, taskbar::shows_flashing()) != s.flashes { let r = s.refresh(); s.check("settings", r) },
            Event::ShowSettings => { let r = s.open(Start::Page(Page::General)); s.check("settings", r) }
            // Our only notification is about a crash report.
            Event::Notice => { let r = s.open(Start::Page(Page::Privacy)); s.check("settings", r) }
            // The taskbar may have moved, or shown or hidden itself for good.
            Event::Theme | Event::Displays | Event::WorkAreaChanged { .. } => timer(session.id(), TIMER_REBUILD, 250),
            Event::Timer(TIMER_REBUILD) => {
                let (now, seen) = (platform::theme::System { wall: s.system.wall, ..look() }, monitors());
                // A new wallpaper is announced the same way as a new colour.
                s.ask_colour();
                let moved = seen.len() != s.screens.len() || seen.iter().zip(&s.screens).any(|(a, b)| !a.same(b));
                rebuild = now != s.system || moved;
                let low = taskbar::at_bottom();
                if s.start_watch.is_none() { s.start_watch = StartWatch::new().ok() }
                if low && !s.low { taskbar.borrow_mut().hide(s.set.hide_taskbar && !s.safe) }
                s.low = low;
                (s.system, s.screens) = (now, seen);
                if rebuild && s.set.wallpaper && !early { s.worker.send(Job::Wallpaper(Some(s.wallpaper()))) }
            }
            Event::ExplorerRestarted => {
                taskbar.borrow_mut().hide(s.set.hide_taskbar && !s.safe);
                s.low = taskbar::at_bottom();
                s.reserve();
                // The one from before belonged to the old Explorer, or there was none.
                s.start_watch = StartWatch::new().ok();
                if std::mem::take(&mut early) { step("the desktop is there"); s.worker.send(Job::Wallpaper(Some(s.wallpaper()))); s.remind() }
                timer(session.id(), TIMER_REBUILD, 1000);
            }
            Event::Hotkey(control_center::HOTKEY) => if let Some(m) = s.screens.first().copied() { s.toggle_panel(View::Panel, m, true, platform::apps::front().map_or(0, |f| f.0), None) },
            Event::Notes(n) => s.notes = n.clone(),
            // Nor over the ambient screen, where whoever walks past could read it. It is in the list.
            Event::Arrived(n, calm) => if !s.ambient.as_ref().is_some_and(Ambient::is_open) && s.set.control_center.pop.shows(*calm) && let Some(m) = s.screens.first().copied() { s.pop(m, n.clone()) },
            // The desktop has it when nothing is open.
            Event::NobodyLeft => give_to(0, session.id()),
            Event::Timer(TIMER_TASKBAR) => if s.reveal_again() { step("the taskbar didn't come, asked again") },
            Event::Timer(bar::TIMER_CLOCK) => s.listener.minute(),
            Event::Timer(TIMER_REST) => s.g.rest(),
            _ => {}
        }
        let (mut wanted, mut show, mut search, mut panel, mut all) = (None, false, false, None, None);
        // GNOME behavior: tapping Super (Windows) opens Activities Overview; dock button opens Apps.
        let (mut button, mut reveal) = (None, false);
        if matches!(e, Event::WindowsKey) { if s.overview.is_some() { all = Some(true) } else { button = Some(false) } }
        if matches!(e, Event::Foreground | Event::WindowsStart(_) | Event::Timer(TIMER_SEARCH)) {
            let began = std::time::Instant::now();
            let was = s.start.as_ref().is_some_and(|x| x.is_open());
            // Shows in which order Windows reports its own, which differs from time to time.
            if timing {
                let what = match e { Event::Foreground => "front changed", Event::WindowsStart(true) => "start came", Event::WindowsStart(false) => "start went", _ => "time is up" };
                step(&format!("{what}: windows' own {:?}, visible {}, ours open {was}, waiting {}", native(), s.start_watch.as_ref().is_some_and(|w| w.visible()), s.instead.is_some()));
            }
            let r = s.replace_windows(matches!(e, Event::Timer(TIMER_SEARCH)));
            s.check("start", r);
            if last_pressed() != pressed { pressed = last_pressed(); step(&format!("asked for the front at {pressed}")) }
            if !was && s.start.as_ref().is_some_and(|x| x.is_open()) { step(&format!("start took over in {:.1} ms", began.elapsed().as_secs_f32() * 1000.)) }
        }
        if let Some(p) = &mut s.panel {
            let done = if matches!(e, Event::Timer(bar::TIMER_CLOCK)) { p.minute() } else { p.handle(&e) };
            for r in p.requests() {
                let mut n = s.set.clone();
                match r {
                    control_center::Request::Dark(on) => n.mode = mode(on, s.system.dark),
                    control_center::Request::Notes => n.control_center.notifications = true,
                    control_center::Request::Tiles(t) => n.control_center.tiles = t,
                }
                wanted = Some(n);
            }
            s.check("control center", done)
        }
        let fewer = match (&e, &only) { (Event::WindowList(w), Some(t)) => Some(Event::WindowList(w.iter().filter(|w| w.title.starts_with(t)).cloned().collect())), _ => None };
        let mut overview_search = None;
        if let Some(o) = &mut s.overview {
            let done = o.handle(fewer.as_ref().unwrap_or(&e));
            for r in o.requests() {
                match r {
                    overview::Request::Search(text, back) => overview_search = Some((text, back)),
                }
            }
            s.check("overview", done)
        }
        if let Some((text, back)) = overview_search {
            if let Some(l) = &mut s.launcher {
                let done = l.open_with(&text, back);
                s.check("launcher", done);
            }
        }
        if matches!(e, Event::Hotkey(overview::HOTKEY)) { all = Some(true) }
        if let Event::Hotkey(id @ (overview::NEXT | overview::PREVIOUS)) = e {
            let began = std::time::Instant::now();
            s.step_overview(if id == overview::NEXT { 1 } else { -1 });
            step(&format!("overview stepped in {:.1} ms", began.elapsed().as_secs_f32() * 1000.));
        }
        if let Some(b) = &mut s.bar {
            let done = b.handle(&e);
            for r in b.requests() {
                match r {
                    bar::Request::Exit => return false,
                    bar::Request::Settings(n) => wanted = Some(n),
                    bar::Request::OpenSettings => show = true,
                    bar::Request::ShowTaskbar => reveal = true,
                    bar::Request::OpenLauncher => search = true,
                    bar::Request::OpenOverview => all = Some(false),
                    bar::Request::Card { card, monitor, keyboard, back, from } => {
                        let view = match card { bar::Card::ControlCenter => View::Panel, bar::Card::Music => View::Music, bar::Card::Today => View::Today, bar::Card::Notes => View::Notes };
                        panel = Some((view, monitor, keyboard, back, from));
                    }
                }
            }
            s.check("bar", done);
        }
        let mut sound = None;
        if let Some(n) = &mut s.notch {
            let done = n.handle(&e);
            // The keyboard brought the bar to the front.
            if matches!(e, Event::Hotkey(bar::HOTKEY)) { n.raise() }
            for r in n.requests() {
                match r {
                    notch::Request::KeepCopies => { let mut n = s.set.clone(); n.notch.clips = true; wanted = Some(n) }
                    notch::Request::Connect(a) => { let mut n = s.set.clone(); match a { Agent::Claude => n.notch.agents = true, Agent::Codex => n.notch.codex = true } wanted = Some(n) }
                    notch::Request::ShowLimits => { let mut n = s.set.clone(); n.notch.limits = true; wanted = Some(n) }
                    notch::Request::Place(at) => { let mut n = s.set.clone(); n.notch.at = at; wanted = Some(n) }
                    notch::Request::Sound(keyboard, back) => sound = Some((keyboard, back)),
                }
            }
            s.check("notch", done);
            let r = s.beside();
            s.check("notch", r);
        }
        if let Some(d) = &mut s.dock {
            let done = d.handle(&e);
            for r in d.requests() {
                match r {
                    dock::Request::Exit => return false,
                    dock::Request::Pins(p) => { s.pins.pins = p; if let Err(x) = store::save(&pins_file, &s.pins) { note(&format!("saving pins: {x}")) } }
                    dock::Request::Settings(n) => wanted = Some(n),
                    dock::Request::Start(keyboard) => button = Some(keyboard),
                    dock::Request::ShowTaskbar => reveal = true,
                    dock::Request::OpenSettings => show = true,
                    dock::Request::OpenOverview => all = Some(false),
                }
            }
            s.check("dock", done);
        }
        if let (Some((keyboard, back)), Some(m)) = (sound, s.screens.first().copied()) {
            if s.panel.is_some() { s.toggle_panel(View::Sound, m, keyboard, back, Some((m.free.left + m.free.right) / 2)) } else { s.worker.send(Job::Open("ms-settings:sound".into())) }
        }
        if let Some((view, monitor, keyboard, back, from)) = panel { s.toggle_panel(view, monitor, keyboard, back, Some(from)) }
        if let Some(keyboard) = all {
            let began = std::time::Instant::now();
            s.toggle_overview(keyboard);
            step(&format!("overview toggled in {:.1} ms", began.elapsed().as_secs_f32() * 1000.));
        }
        if reveal {
            s.asks = 0;
            s.reveal();
            if last_pressed() != pressed { pressed = last_pressed(); step(&format!("asked for the front at {pressed}")) }
        }
        if let Some(keyboard) = button {
            let began = std::time::Instant::now();
            // With Windows' own Start open, ours has to wait until that is gone.
            let r = if matches!(native(), Some(Native::Start | Native::Search)) { s.close_theirs(Instead::Start(keyboard)); Ok(()) } else { s.toggle_start(keyboard).map(|_| ()) };
            if last_pressed() != pressed { pressed = last_pressed(); step(&format!("asked for the front at {pressed}")) }
            step(&format!("start toggled in {:.1} ms", began.elapsed().as_secs_f32() * 1000.));
            s.check("start", r);
        }
        let mut page = Page::General;
        // The pointer and the keys come often, and change nothing that the notch knows.
        let knows = !matches!(e, Event::Pointer(..) | Event::Typing | Event::Move { .. } | Event::Leave { .. }) && (s.companion.is_some() || s.ambient.as_ref().is_some_and(Ambient::is_open));
        let glance = knows.then(|| s.notch.as_ref().map(Notch::known));
        if let Some(a) = &mut s.ambient {
            let done = glance.as_ref().map_or(Ok(()), |g| a.tell(&g.clone().unwrap_or_default())).and_then(|_| a.handle(&e));
            s.check("ambient", done);
        }
        let covered = s.ambient.as_ref().is_some_and(Ambient::is_open);
        let top = s.dock.as_ref().and_then(Dock::top);
        if let Some(c) = &mut s.companion {
            let done = c.dock(top).and_then(|_| c.cover(covered)).and_then(|_| glance.as_ref().map_or(Ok(()), |g| c.tell(g.as_ref()))).and_then(|_| c.handle(&e));
            for r in c.requests() {
                match r {
                    companion::Request::Set(n) => wanted = Some(Settings { companion: n, ..s.set.clone() }),
                    companion::Request::OpenSettings => (show, page) = (true, Page::Companion),
                }
            }
            s.check("companion", done);
        }
        let mut asked = vec![];
        if let Some(x) = &mut s.start {
            let done = x.handle(&e);
            asked = x.requests();
            s.check("start", done);
        }
        for r in asked {
            let done = match r {
                start::Request::Pins(pins) => { s.save("start.toml", &Pins { pins, chosen: true }); Ok(()) }
                start::Request::Search(text) => { let back = s.start.as_ref().map_or(0, |x| x.back()); s.launcher.as_mut().map_or(Ok(()), |l| l.open_with(&text, back)) }
                start::Request::Opened(what) => { if let Some(l) = &mut s.launcher { l.opened(&what) } Ok(()) }
                start::Request::Shown(on) => s.dock.as_mut().map_or(Ok(()), |d| d.started(on)),
            };
            s.check("start", done);
        }
        let mut tasks = vec![];
        if let Some(l) = &mut s.launcher {
            let began = std::time::Instant::now();
            let was = l.is_open();
            l.lend(s.notch.as_ref().map(Notch::copies));
            let done = if search { l.toggle() } else { l.handle(fewer.as_ref().unwrap_or(&e)) };
            if !l.is_open() { l.lend(None) }
            if timing && was && matches!(e, Event::Deactivated { .. }) { step(if l.is_open() { "launcher took the keyboard back" } else { "launcher lost the keyboard" }) }
            // Says how long, never what was typed.
            let what = match &e { Event::Hotkey(launcher::HOTKEY) => "launcher toggled", Event::Typed { .. } => "launcher answered", Event::Found { .. } => "launcher added files", _ => "" };
            if !what.is_empty() { step(&format!("{what} in {:.1} ms", began.elapsed().as_secs_f32() * 1000.)) }
            for r in l.requests() {
                match r {
                    launcher::Request::Apps(apps) => s.save("apps.toml", &Installed { apps }),
                    launcher::Request::History(h) => s.save("history.toml", &h),
                    launcher::Request::Do(c) => tasks.push(c),
                    launcher::Request::Pin(app) => {
                        let pins = s.start.as_mut().map_or(Ok(None), |x| x.add(app));
                        if let Ok(Some(pins)) = &pins { s.save("start.toml", &Pins { pins: pins.clone(), chosen: true }) }
                        s.check("start", pins.map(|_| ()));
                    }
                }
            }
            s.check("launcher", done);
        }
        for c in tasks {
            match c {
                Command::Look(dark) => { let mut n = s.set.clone(); n.mode = mode(dark, s.system.dark); wanted = Some(n) }
                Command::Overview => s.toggle_overview(true),
                Command::Settings => show = true,
                Command::Mute(_) => s.watch.toggle_mute(),
                Command::Play(_) => s.watch.toggle_play(),
                Command::Next | Command::Previous => s.watch.skip(c == Command::Next),
                // The launcher does these itself.
                Command::Desktop | Command::Lock | Command::Sleep | Command::SignOut | Command::Restart | Command::ShutDown => {}
            }
        }
        let (mut news, mut ambient_now) = (false, false);
        if let Some(w) = &mut s.window {
            let done = w.handle(&e);
            for r in w.requests() {
                match r {
                    settings::Request::Settings(n) => wanted = Some(n),
                    settings::Request::Startup(on) => s.worker.send(Job::Startup(Some(on), testing())),
                    settings::Request::StartupApps => s.worker.send(Job::Open("ms-settings:startupapps".into())),
                    settings::Request::TaskbarPage => s.worker.send(Job::Open("ms-settings:taskbar".into())),
                    // All of ours are let go, or pressing one would do its job instead of being recorded.
                    settings::Request::Recording(true) => { release_shortcuts(); (s.recording, s.win_key) = (true, None) }
                    settings::Request::Recording(false) => { s.recording = false; if !s.safe { s.fixed_shortcuts(); } s.take_shortcut(None); s.take_windows_key() }
                    settings::Request::Forget => match &mut s.launcher { Some(l) => l.forget(), None => s.save("history.toml", &History::default()) },
                    settings::Request::Welcomed => { s.set.welcomed = true; s.save("settings.toml", &s.set) }
                    // In safe mode there would be nothing left on screen to reach us by.
                    settings::Request::Close => { if s.safe { return false } (s.window, s.recording) = (None, false) }
                    settings::Request::Normal => {
                        s.safe = false;
                        // From here on, crashes count afresh.
                        ended_well();
                        taskbar.borrow_mut().hide(s.set.hide_taskbar);
                        s.fixed_shortcuts();
                        s.take_shortcut(None);
                        s.listen();
                        s.worker.send(Job::Wallpaper(Some(s.wallpaper())));
                        rebuild = true;
                    }
                    settings::Request::Exit => return false,
                    settings::Request::Uninstall => { leaving = Some(Leaving::Asked); return false }
                    settings::Request::Ambient => ambient_now = true,
                    settings::Request::ScreenTimes => s.worker.send(Job::Open("ms-settings:powersleep".into())),
                    settings::Request::Source => s.worker.send(Job::Open(product::SOURCE.into())),
                    settings::Request::Form(f) => s.worker.send(Job::Open(product::form(f))),
                    settings::Request::Read(p) => s.worker.send(Job::Open(product::page(p))),
                    settings::Request::Releases => s.worker.send(Job::Open(product::releases())),
                    settings::Request::Licences => s.show_licences(),
                    settings::Request::CopyReport => if let Some(r) = s.known().report { clipboard::copy(&r); },
                    settings::Request::EmailReport => if let (Some(r), Some(to)) = (s.known().report, product::support()) { s.worker.send(Job::Open(shell_core::crash::email(to, &format!("{} crash report", product::NAME), &r))) },
                    settings::Request::DeleteReport => { let _ = std::fs::remove_file(dir.join(LAST_CRASH)); news = true }
                }
            }
            s.check("settings", done);
        }
        if ambient_now && let Some(a) = &mut s.ambient { let r = a.show_now(); s.check("ambient", r) }
        if news { let r = s.refresh(); s.check("settings", r) }
        if show { let r = s.open(Start::Page(page)); s.check("settings", r) }
        if let Some(n) = wanted {
            let mut n = n.tidy();
            n.welcomed |= s.set.welcomed;
            if n.hide_taskbar != s.set.hide_taskbar { taskbar.borrow_mut().hide(n.hide_taskbar && !s.safe) }
            // The agents' settings change with ours. If that fails, the switch goes back.
            if n.notch.agents != s.set.notch.agents { s.links.claude = helpers::set(Agent::Claude, n.notch.agents); n.notch.agents &= s.links.claude == Link::On }
            if n.notch.codex != s.set.notch.codex { s.links.codex = helpers::set(Agent::Codex, n.notch.codex); n.notch.codex &= s.links.codex == Link::On }
            // Without the hooks, nothing listens to the status line.
            n.notch.limits &= n.notch.agents;
            if n.notch.limits != s.set.notch.limits { s.links.line = helpers::line(n.notch.limits); n.notch.limits &= s.links.line == Link::On }
            // A dock at the side starts below the bar, so both have to ask for space again, in order.
            if (n.bar.enabled, n.bar.hide) != (s.set.bar.enabled, s.set.bar.hide) { platform::shell::ask_again() }
            let old = std::mem::replace(&mut s.set, n);
            if (old.launcher.enabled, &old.launcher.shortcut) != (s.set.launcher.enabled, &s.set.launcher.shortcut) { s.take_shortcut(Some(&old.launcher.shortcut)) }
            if old.overview.enabled != s.set.overview.enabled && !s.safe { s.fixed_shortcuts(); }
            rebuild = true;
            s.save("settings.toml", &s.set);
            match (old.control_center.listens(), s.set.control_center.listens()) {
                // Windows asks the user, the first time.
                (false, true) if !s.safe => s.listener.ask(),
                (true, false) => s.listen(),
                _ => {}
            }
            if old.accent != s.set.accent { s.ask_colour() }
            if (old.wallpaper, old.mode, &old.theme) != (s.set.wallpaper, s.set.mode, &s.set.theme) && (old.wallpaper || s.set.wallpaper) { s.worker.send(Job::Wallpaper(Some(s.wallpaper()))) }
            REPORTS.store(s.set.crash_reports, Ordering::Relaxed);
            // Whoever turns reports off doesn't want the old one kept either.
            if old.crash_reports && !s.set.crash_reports { for f in [CRASHED, LAST_CRASH] { let _ = std::fs::remove_file(dir.join(f)); } }
        }
        // A bar that hides itself stays while a card is open below it, and comes when the pointer is at the hidden notch, which lies over its edge.
        let needed = s.panel.as_ref().and_then(|p| p.open_on()).or_else(|| s.screens.first().map(|m| m.rect).filter(|_| s.notch.as_ref().is_some_and(|n| n.touched())));
        if let Some(b) = &mut s.bar { b.keep(needed) }
        // The hidden notch comes and goes with it.
        let out = s.bar.as_ref().zip(s.screens.first()).is_some_and(|(b, m)| b.is_out(m.rect));
        if let Some(n) = &mut s.notch { let r = n.along(out); s.check("notch", r) }
        if rebuild { step("rebuilding"); let r = s.build(); s.check("rebuild", r); step("rebuilt") }
        if rebuild || matches!(e, Event::Foreground | Event::Fullscreen { .. } | Event::WindowList(_) | Event::Timer(TIMER_RESERVE | TIMER_REBUILD)) { s.guard(); s.take_windows_key() }
        if matches!(e, Event::Foreground | Event::Fullscreen { .. } | Event::WindowList(_) | Event::Timer(TIMER_EDGE)) { s.guard.raise() }
        // For about half a second after space was reserved, Windows puts the taskbar in front again and again, and tells nobody.
        if s.taskbar_away() && (rebuild || matches!(e, Event::Foreground | Event::Timer(TIMER_RESERVE | TIMER_REBUILD))) { timer(s.control, TIMER_EDGE, 1000) }
        if let Event::Move { win, x, y } = e && let Some(at) = s.guard.touched(win, x, y) && let Some(d) = &s.dock { d.touched(at) }
        if std::mem::replace(&mut drawn, s.g.drawn()) != s.g.drawn() { timer(session.id(), TIMER_REST, 5000) }
        true
    });
    notice::hide(s.control);
    // Windows may end us at any moment while it removes us, so the quickest goes first.
    if leaving.is_some() { taskbar.borrow_mut().restore(); for a in Agent::ALL { helpers::set(a, false); } helpers::line(false); }
    // The desktop goes back to how it was. Whoever chose another wallpaper meanwhile keeps that next time, too.
    let theirs = wallpaper::leave(&s.wallpaper()).is_ok_and(|w| w == Wall::Theirs);
    if s.set.wallpaper && theirs { s.set.wallpaper = false; s.save("settings.toml", &s.set) }
    drop(s);
    taskbar.borrow_mut().restore();
    ended_well();
    platform::package::done();
    // Only Windows can remove a package, and only the user should tell it to.
    if leaving == Some(Leaving::Asked) { platform::apps::open("ms-settings:appsfeatures"); }
    Ok(())
}
