//! The top bar: floating groups for the active app, what's playing, and status.
//!
//! Two windows share the work, as in the dock. The *picture* window reaches across the screen, shows everything and
//! ignores input. The *input* window is invisible and exists only where a group is, so what lies between the groups,
//! such as the tabs of a browser, takes its own clicks.
#![forbid(unsafe_code)]
mod content;

use content::{Content, Part, Side, groups};
use platform::access::{Access, Control, Role};
use platform::comp::*;
use platform::gfx::{Align, Canvas, Font, Gfx, Scene};
use platform::shell::{AppBar, Monitor};
use platform::notes::Notes;
use platform::status::{Status, Watch};
use platform::system::{Power, clock, power};
use platform::window::{Kind, Surface, cancel_timer, timer};
use platform::worker::{Job, Worker};
use platform::{Event, Interface, Key, Rect, Result, WinId, apps};
use shell_core::apps::{Handle, Window};
use shell_core::settings::Settings;
use std::rc::Rc;
use ui::menu::From;
use ui::motion::{slide, v2, v3};
use ui::{Glass, Menu, Outcome, Row, Sheet, Theme, glass::LOW, paint};

pub const TIMER_CLOCK: usize = 20;
/// The pointer has rested at the top edge.
const TIMER_COME: usize = 21;
/// Nobody uses the bar any more.
const TIMER_GO: usize = 22;
/// It has slid out of sight.
const TIMER_GONE: usize = 23;
pub const HOTKEY: i32 = 2;
const HEIGHT: f32 = 38.;
/// Room between the end of a group and what is on it.
const EDGE: f32 = 3.;
const MARGIN: f32 = 8.;
const ICON: f32 = 16.;
const COVER: f32 = 26.;
/// Icons of apps with notifications, and how far apart they are.
const FACE: f32 = 20.;
const OVER: f32 = 13.;

/// How much of a hidden bar still feels the pointer, in physical pixels at any scaling.
const FEELER: i32 = 2;
/// How long the pointer rests at the edge before the bar comes, in milliseconds. Passing by on the way to a tab isn't enough.
const COME_AFTER: u32 = 180;
/// How long the bar stays after the pointer left it, and when it has just started. Between the groups the pointer isn't
/// on it, so this has to be enough to go from the middle of the edge to a group at its end.
const GO_AFTER: u32 = 800;
const FIRST: u32 = 2500;
/// The buttons of a maximised window lie in the corner. There the bar stays away, so that throwing the pointer there still closes the window.
const CORNER: f32 = 140.;

/// What opens below the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card { ControlCenter, Music, Today, /** Only the notifications. */ Notes }

pub enum Request {
    Settings(Settings),
    OpenSettings,
    ShowTaskbar,
    OpenLauncher,
    OpenOverview,
    /// Open the Control Center or another card, or close it if it is open. `back` is the app that gets the keyboard afterwards.
    /// `from` is the middle of the button that asked, across the screen.
    Card { card: Card, monitor: Monitor, keyboard: bool, back: Handle, from: i32 },
    Exit,
}

/// Space the bar takes at the top of the screen, at 100% scaling, plus a gap.
pub const BELOW: f32 = 2. * MARGIN + HEIGHT;

#[derive(Clone)]
enum Act { Search, Overview, Settings, Dock, Hide, AllMonitors, NowPlaying, WindowsSettings, Taskbar, Ask(Power), Do(Power), Exit, Nothing }

struct Button { part: Part, label: String, left: f32, right: f32, /** Only text. */ quiet: bool }

struct Group { side: Side, sheet: Sheet, picture: SpriteVisual, content: Vec<Content>, empty: bool, left: f32, width: f32 }

/// The bar on one monitor.
struct Strip {
    /// Must go before the window it belongs to.
    bar: AppBar,
    input: Surface,
    picture: Surface,
    scene: Scene,
    access: Access,
    monitor: Monitor,
    groups: Vec<Group>,
    buttons: Vec<Button>,
    /// Where the groups take clicks: up to the edge of the screen, so throwing the pointer there works.
    solid: Vec<Rect>,
    glow: SpriteVisual,
    lit: Option<usize>,
    pressed: Option<usize>,
    hidden: bool,
    /// It hides itself while nobody uses it.
    hides: bool,
    away: Away,
    /// The pointer is on it.
    inside: bool,
    /// The corner is left to a maximised window.
    corner: bool,
    /// Pointer is currently resting in the GNOME top-left hot corner.
    hot_corner: bool,
}

/// Whether the bar is out of sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Away { No, /** On its way out, in a window that still has its full size. */ Leaving, Yes }

pub struct Bar {
    g: Rc<Gfx>,
    worker: Worker,
    watch: Watch,
    control: WinId,
    /// The screens are on.
    awake: bool,
    theme: Theme,
    set: Settings,
    strips: Vec<Strip>,
    status: Status,
    notes: Notes,
    clock: String,
    windows: Vec<Window>,
    front: Handle,
    /// Name shown for the app in front.
    name: String,
    desktop: bool,
    menu: Option<Menu<Act>>,
    /// Strip the menu was opened from.
    menu_on: usize,
    /// Strip that has keyboard focus.
    focus: Option<usize>,
    /// The monitor where something else needs the bar, such as a card that is open below it.
    kept: Option<Rect>,
    out: Vec<Request>,
}

impl Bar {
    pub fn new(g: Rc<Gfx>, worker: Worker, watch: Watch, control: WinId, theme: Theme, set: Settings, monitors: &[Monitor]) -> Result<Self> {
        watch.show_media(set.bar.now_playing);
        watch.resend();
        worker.send(Job::ListWindows);
        let mut b = Self { g, worker, watch, control, awake: true, theme, set, strips: vec![], status: Status::default(), notes: Notes::Off, clock: String::new(), windows: vec![], front: 0, name: "Desktop".into(), desktop: true, menu: None, menu_on: 0, focus: None, kept: None, out: vec![] };
        b.look_ahead();
        b.build(monitors)?;
        Ok(b)
    }
    pub fn requests(&mut self) -> Vec<Request> { std::mem::take(&mut self.out) }

    pub fn update(&mut self, theme: Theme, set: Settings, monitors: &[Monitor]) -> Result<()> {
        let wanted = if set.bar.all_monitors { monitors.len() } else { 1 };
        if self.theme == theme && self.set.bar == set.bar && self.set.notch.enabled == set.notch.enabled && self.set.control_center.enabled == set.control_center.enabled && self.strips.len() == wanted && self.strips.iter().zip(monitors).all(|(s, m)| s.monitor.same(m)) { self.set = set; return Ok(()) }
        if set.bar.now_playing != self.set.bar.now_playing { self.watch.show_media(set.bar.now_playing) }
        (self.theme, self.set, self.menu, self.focus) = (theme, set, None, None);
        self.build(monitors)
    }

    fn build(&mut self, monitors: &[Monitor]) -> Result<()> {
        // One that is out of sight stays there, so changing the look doesn't make it flash.
        let away: Vec<Rect> = self.strips.iter().filter(|s| s.away != Away::No).map(|s| s.monitor.rect).collect();
        let first = self.strips.is_empty();
        self.strips.clear();
        let n = if self.set.bar.all_monitors { monitors.len() } else { 1 };
        for m in monitors.iter().take(n) { self.strips.push(Strip::new(&self.g, &self.theme, *m, self.set.bar.hide)?) }
        for s in &mut self.strips {
            if self.set.bar.hide && away.contains(&s.monitor.rect) { s.away = Away::Yes; s.scene.root.SetIsVisible(false)? }
            s.place()
        }
        if self.set.bar.hide { timer(self.control, TIMER_GO, if first { FIRST } else { GO_AFTER }) }
        self.tick();
        self.draw()?;
        self.refresh_fullscreen();
        Ok(())
    }

    /// Call after building, and after Explorer restarts, when Windows forgets reserved space.
    pub fn reserve(&mut self) { for s in &mut self.strips { s.reserve() } }

    fn tick(&mut self) {
        let (text, wait) = clock();
        self.clock = text;
        // Nobody sees the clock while the screens are off.
        if self.awake { timer(self.control, TIMER_CLOCK, wait) } else { cancel_timer(self.control, TIMER_CLOCK) }
    }

    /// Notes which app is in front. Windows panels don't count, so the name stays put under them.
    fn look_ahead(&mut self) { if let Some((f, desktop)) = apps::front() { (self.front, self.desktop) = (f, desktop) } }

    fn draw(&mut self) -> Result<()> {
        if self.desktop { self.name = "Desktop".into() }
        // A new window isn't in the list yet; keep the old name until it is.
        else if let Some(w) = self.windows.iter().find(|w| w.handle == self.front) { self.name = w.app.name.clone() }
        let cards = self.set.control_center.enabled;
        for (i, s) in self.strips.iter_mut().enumerate() {
            // On the main screen the notch shows what's playing.
            let playing = self.set.bar.now_playing && !(i == 0 && self.set.notch.enabled);
            s.draw(&self.g, &self.theme, &groups(&self.name, &self.status, &self.clock, playing, &self.notes), cards)?
        }
        Ok(())
    }

    /// From where to where the main screen's bar is free between the groups at its sides, in pixels from its left end.
    pub fn free(&self) -> Option<[f32; 2]> {
        let s = self.strips.first()?;
        let (full, gap) = (s.monitor.free.width() as f32, MARGIN * s.monitor.scale);
        let end = |side: fn(Side) -> bool| s.groups.iter().filter(move |g| side(g.side) && !g.empty);
        let left = end(|s| s == Side::Left).map(|g| g.left + g.width).fold(0., f32::max);
        let right = end(|s| !matches!(s, Side::Left | Side::Middle)).map(|g| g.left).fold(full, f32::min);
        Some([left + gap, right - gap])
    }

    fn refresh_fullscreen(&mut self) {
        for s in &mut self.strips {
            s.hidden = apps::fullscreen_on(s.monitor.rect);
            if s.hidden { s.inside = false }
            for w in [&s.picture, &s.input] { w.show(!s.hidden) }
        }
    }

    /// Whether the bar has to stay on this monitor.
    fn used(&self, i: usize) -> bool {
        let s = &self.strips[i];
        s.inside || s.pressed.is_some() || self.focus == Some(i) || self.menu.is_some() && self.menu_on == i || self.kept == Some(s.monitor.rect)
    }
    /// Brings a hidden bar back.
    fn come(&mut self, i: usize) -> Result<()> { let t = self.theme.time.travel; self.strips[i].come(&self.g, t, self.theme.animate) }
    /// Hides what isn't used in a moment, unless it is by then.
    fn plan_to_go(&self) { if self.set.bar.hide { timer(self.control, TIMER_GO, GO_AFTER) } }
    fn go(&mut self) -> Result<()> {
        if !self.set.bar.hide { return Ok(()) }
        let mut going = false;
        for i in 0..self.strips.len() {
            if self.strips[i].away != Away::No || self.used(i) { continue }
            self.strips[i].go(&self.g, self.theme.time.travel, self.theme.animate)?;
            going = true;
        }
        if going { timer(self.control, TIMER_GONE, if self.theme.animate { self.theme.time.travel + 20 } else { 1 }) }
        Ok(())
    }
    /// Whether a bar that hides itself is in sight on this monitor at the moment.
    pub fn is_out(&self, monitor: Rect) -> bool { self.set.bar.hide && self.strips.iter().any(|s| s.monitor.rect == monitor && s.away == Away::No) }
    /// Something else needs the bar on this monitor: a card below it, or the hidden notch that lies over its edge.
    pub fn keep(&mut self, monitor: Option<Rect>) {
        if monitor == self.kept { return }
        self.kept = monitor;
        let away = self.strips.iter().any(|s| Some(s.monitor.rect) == monitor && s.away != Away::No);
        if away { timer(self.control, TIMER_COME, COME_AFTER) }
        self.plan_to_go();
    }

    pub fn handle(&mut self, e: &Event) -> Result<()> {
        let win = match *e {
            Event::Move { win, .. } | Event::Leave { win } | Event::Down { win, .. } | Event::Up { win, .. } | Event::RightUp { win, .. } | Event::Key { win, .. } | Event::Deactivated { win } | Event::Access { win, .. } | Event::Fullscreen { win, .. } => win,
            _ => 0,
        };
        if let Some(m) = self.menu.as_mut().filter(|m| m.id() == win) {
            match m.handle(&self.g, e)? {
                Outcome::Open => {}
                Outcome::Closed => self.close_menu(!matches!(e, Event::Deactivated { .. })),
                Outcome::Picked(a) => { self.close_menu(true); self.act(a)? }
            }
            return Ok(());
        }
        match e {
            // A new window comes to the front before it is visible, so look again now.
            Event::WindowList(w) => { self.windows = w.clone(); self.look_ahead(); self.corners(); return self.draw() }
            Event::Status(s) => { self.status = s.clone(); return self.draw() }
            Event::Notes(n) => { self.notes = n.clone(); return self.draw() }
            Event::Screens(on) if *on == self.awake => return Ok(()),
            Event::Timer(TIMER_CLOCK) | Event::ClockChanged | Event::Screens(_) => {
                if let Event::Screens(on) = e { self.awake = *on }
                self.tick();
                // Wi-Fi strength has no change event, so look once a minute.
                self.watch.refresh();
                return self.draw();
            }
            Event::Foreground => {
                self.look_ahead();
                self.refresh_fullscreen();
                self.corners();
                return self.draw();
            }
            Event::Timer(TIMER_COME) => {
                for i in 0..self.strips.len() { if self.strips[i].away != Away::No && self.used(i) { self.come(i)? } }
                return Ok(());
            }
            Event::Timer(TIMER_GO) => return self.go(),
            Event::Timer(TIMER_GONE) => { for s in &mut self.strips { s.gone()? } return Ok(()) }
            Event::Hotkey(HOTKEY) if !self.strips.is_empty() => {
                self.come(0)?;
                let s = &mut self.strips[0];
                s.input.activate();
                self.focus = Some(0);
                return s.light(&self.g, &self.theme, Some(0), true);
            },
            _ => {}
        }
        let Some(i) = self.strips.iter().position(|s| s.input.id() == win) else { return Ok(()) };
        let s = &mut self.strips[i];
        // What is on a bar that nobody can see can't be meant.
        if s.away != Away::No {
            match *e {
                Event::Move { x, .. } if s.away == Away::Yes => {
                    if s.in_corner(x) && apps::maximized_on(s.monitor.rect) { s.leave_corner(true); s.inside = false; return Ok(()) }
                    if !std::mem::replace(&mut s.inside, true) { timer(self.control, TIMER_COME, COME_AFTER) }
                    return Ok(());
                }
                Event::Down { .. } => { s.inside = true; return self.come(i) }
                Event::Move { .. } | Event::Access { .. } => { s.inside |= matches!(e, Event::Move { .. }); self.come(i)?; self.plan_to_go() }
                Event::Leave { .. } => { s.inside = false; cancel_timer(self.control, TIMER_COME); return Ok(()) }
                _ => {}
            }
        }
        let s = &mut self.strips[i];
        match *e {
            Event::Move { x, y, .. } => {
                s.inside = true;
                let hot = (6. * s.monitor.scale) as i32;
                let in_hot = x <= hot && y <= hot;
                if in_hot && !s.hot_corner && self.set.overview.enabled && !apps::fullscreen_on(s.monitor.rect) {
                    s.hot_corner = true;
                    self.out.push(Request::OpenOverview);
                } else if !in_hot {
                    s.hot_corner = false;
                }
                let at = s.at(x, y);
                s.light(&self.g, &self.theme, at, false)?
            }
            Event::Leave { .. } => { (s.pressed, s.inside, s.hot_corner) = (None, false, false); s.light(&self.g, &self.theme, None, false)?; self.plan_to_go() }
            Event::Down { x, y, .. } => { s.pressed = s.at(x, y); s.lit = s.pressed; s.shine(&self.g, &self.theme, false)? }
            Event::Up { x, y, .. } => { let (at, was) = (s.at(x, y), s.pressed.take()); s.shine(&self.g, &self.theme, false)?; if let Some(b) = at.filter(|_| at == was) { self.press(i, b, false)? } }
            Event::Fullscreen { .. } => self.refresh_fullscreen(),
            Event::Deactivated { .. } => { self.focus = None; s.light(&self.g, &self.theme, None, false)?; self.plan_to_go() }
            Event::Access { id, focus, .. } if id > 0 && (id as usize) <= s.buttons.len() => {
                if focus { s.light(&self.g, &self.theme, Some(id as usize - 1), true)? } else { self.press(i, id as usize - 1, true)? }
            }
            Event::Key { key, with, .. } if self.focus == Some(i) => {
                let (n, at) = (s.buttons.len(), s.lit.unwrap_or(0));
                match key {
                    Key::Tab if with.shift => s.light(&self.g, &self.theme, Some((at + n - 1) % n), true)?,
                    Key::Right | Key::Tab => s.light(&self.g, &self.theme, Some((at + 1) % n), true)?,
                    Key::Left => s.light(&self.g, &self.theme, Some((at + n - 1) % n), true)?,
                    Key::Home => s.light(&self.g, &self.theme, Some(0), true)?,
                    Key::End => s.light(&self.g, &self.theme, Some(n - 1), true)?,
                    Key::Enter | Key::Down => self.press(i, at, true)?,
                    Key::Escape => apps::focus(self.front),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn press(&mut self, strip: usize, button: usize, keyboard: bool) -> Result<()> {
        let card = match self.strips[strip].buttons[button].part { Part::Network | Part::Volume | Part::Battery => Some(Card::ControlCenter), Part::Playing => Some(Card::Music), Part::Clock => Some(Card::Today), Part::Notes => Some(Card::Notes), _ => None };
        if let Some(card) = card.filter(|_| self.set.control_center.enabled) {
            let (s, b) = (&self.strips[strip], &self.strips[strip].buttons[button]);
            self.out.push(Request::Card { card, monitor: s.monitor, keyboard, back: self.front, from: s.monitor.free.left + ((b.left + b.right) / 2.) as i32 });
            return Ok(());
        }
        let open = |t: &str| { self.worker.send(Job::Open(t.into())); Ok(()) };
        match self.strips[strip].buttons[button].part {
            Part::Activities => { self.out.push(Request::OpenOverview); Ok(()) }
            Part::Menu => self.main_menu(strip, keyboard),
            Part::Play => { self.watch.toggle_play(); Ok(()) }
            Part::Network => open("ms-availablenetworks:"),
            Part::Volume => open("ms-settings:sound"),
            Part::Battery => open("ms-settings:powersleep"),
            Part::Clock | Part::Notes => open("ms-actioncenter:"),
            Part::Name | Part::Playing => Ok(()),
        }
    }

    fn main_menu(&mut self, strip: usize, keyboard: bool) -> Result<()> {
        let b = &self.set.bar;
        let mut rows = vec![Row::new("Settings", Act::Settings), Row::Line];
        if self.set.overview.enabled { rows.insert(0, Row::new("Window overview", Act::Overview)) }
        if self.set.launcher.enabled { rows.insert(0, Row::new("Search", Act::Search)) }
        rows.extend([Row::check("Show dock", self.set.dock.enabled, Act::Dock), Row::check("Hide bar automatically", b.hide, Act::Hide), Row::check("Show what's playing", b.now_playing, Act::NowPlaying), Row::check("Show bar on all monitors", b.all_monitors, Act::AllMonitors)]);
        rows.extend([
            Row::Line, Row::new("Windows Settings", Act::WindowsSettings),
        ]);
        // For the few icons there that have no other home.
        if self.set.hide_taskbar { rows.push(Row::new("Show Windows taskbar", Act::Taskbar)) }
        rows.extend([
            Row::Line,
            Row::new("Lock", Act::Do(Power::Lock)), Row::new("Sleep", Act::Do(Power::Sleep)), Row::new("Restart...", Act::Ask(Power::Restart)), Row::new("Shut down...", Act::Ask(Power::ShutDown)),
            Row::Line, Row::new("Exit", Act::Exit),
        ]);
        self.open_menu(strip, "Main menu", rows, keyboard)
    }
    fn open_menu(&mut self, strip: usize, title: &str, rows: Vec<Row<Act>>, keyboard: bool) -> Result<()> {
        let m = self.strips[strip].monitor;
        self.menu_on = strip;
        let at = (m.free.left + (MARGIN * m.scale) as i32, m.free.top + ((MARGIN * 2. + HEIGHT) * m.scale) as i32);
        self.menu = Some(Menu::open(&self.g, &self.theme, m.scale, title, at, From::Below, m.free, rows, keyboard)?);
        Ok(())
    }
    fn close_menu(&mut self, give_back: bool) {
        self.menu = None;
        self.plan_to_go();
        if give_back && self.front != 0 && !self.windows.iter().any(|w| w.handle == self.front && w.minimized) { apps::focus(self.front) }
    }

    /// A maximised window may have come or gone.
    fn corners(&mut self) { for s in &mut self.strips { if s.away == Away::Yes { s.leave_corner(apps::maximized_on(s.monitor.rect)) } } }

    fn act(&mut self, a: Act) -> Result<()> {
        let mut s = self.set.clone();
        match a {
            Act::Search => { self.out.push(Request::OpenLauncher); return Ok(()) }
            Act::Overview => { self.out.push(Request::OpenOverview); return Ok(()) }
            Act::Settings => { self.out.push(Request::OpenSettings); return Ok(()) }
            Act::Dock => s.dock.enabled ^= true,
            Act::Hide => s.bar.hide ^= true,
            Act::AllMonitors => s.bar.all_monitors ^= true,
            Act::NowPlaying => s.bar.now_playing ^= true,
            Act::Taskbar => { self.out.push(Request::ShowTaskbar); return Ok(()) }
            Act::WindowsSettings => { self.worker.send(Job::Open("ms-settings:".into())); return Ok(()) }
            Act::Ask(p) => {
                let (now, title) = if p == Power::Restart { ("Restart now", "Restart this PC?") } else { ("Shut down now", "Shut down this PC?") };
                // "Cancel" comes first, so pressing Enter twice can't restart the PC.
                return self.open_menu(self.menu_on, title, vec![Row::new("Cancel", Act::Nothing), Row::new(now, Act::Do(p))], true);
            }
            Act::Do(p) => return power(p),
            Act::Exit => { self.out.push(Request::Exit); return Ok(()) }
            Act::Nothing => return Ok(()),
        }
        self.out.push(Request::Settings(s));
        Ok(())
    }
}

impl Strip {
    fn new(g: &Gfx, t: &Theme, monitor: Monitor, hides: bool) -> Result<Self> {
        let (picture, input) = (Surface::new(Kind::Picture, "Top bar picture")?, Surface::new(Kind::Input, "Top bar")?);
        let access = Access::new(&input);
        let scene = g.scene(&picture)?;
        let glow = g.comp.CreateSpriteVisual()?;
        glow.SetIsVisible(false)?;
        let mut groups = vec![];
        for side in [Side::Left, Side::Middle, Side::Clock, Side::Notes, Side::Status] {
            let radius = HEIGHT / 2. * monitor.scale;
            let sheet = Sheet::new(g, Glass::low(g, t, radius, monitor.scale)?, radius)?;
            let picture = g.comp.CreateSpriteVisual()?;
            sheet.on.Children()?.InsertAtTop(&picture)?;
            sheet.glass.root.SetIsVisible(false)?;
            scene.root.Children()?.InsertAtTop(&sheet.glass.root)?;
            groups.push(Group { side, sheet, picture, content: vec![], empty: true, left: 0., width: 0. });
        }
        scene.root.Children()?.InsertAtTop(&glow)?;
        let bar = AppBar::new(&input);
        Ok(Self { bar, input, picture, scene, access, monitor, groups, buttons: vec![], solid: vec![], glow, lit: None, pressed: None, hidden: false, hides, away: Away::No, inside: false, corner: false, hot_corner: false })
    }

    /// One that hides itself takes no space, so apps get the whole screen.
    fn reserve(&mut self) {
        let (r, s) = (self.monitor.free, self.monitor.scale);
        if self.hides { self.bar.listen() } else { self.bar.reserve(None, r, ((MARGIN + HEIGHT + LOW) * s).ceil() as i32) }
        // This comes a moment after starting, when the notch already lies in front of the bar. It has to stay there.
        self.picture.resize(self.whole());
        self.fit();
    }
    fn place(&self) {
        self.picture.place(self.whole());
        self.input.place(self.area());
        self.region();
    }
    /// After the bar came or went. The picture keeps its size, and stays where it is.
    fn fit(&self) {
        self.input.resize(self.area());
        self.region();
    }
    fn whole(&self) -> Rect { let r = self.monitor.free; Rect::new(r.left, r.top, r.right, r.top + self.high()) }
    /// Around everything that may take input.
    fn area(&self) -> Rect {
        let (r, s) = (self.monitor.free, self.monitor.scale);
        if self.away == Away::Yes { return Rect::new(r.left, r.top, r.right - if self.corner { (CORNER * s) as i32 } else { 0 }, r.top + FEELER) }
        self.whole()
    }
    /// The parts that do take input. All other clicks reach the window behind.
    fn parts(&self) -> Vec<Rect> {
        let edge = Rect::new(0, 0, self.area().width(), FEELER);
        if self.away == Away::Yes { return vec![edge] }
        // One that hides itself has to feel the pointer that brought it, or it would go and come again all the time.
        self.solid.iter().copied().chain(self.hides.then_some(edge)).collect()
    }
    fn region(&self) { self.input.region(&self.parts()) }
    fn high(&self) -> i32 { ((MARGIN + HEIGHT + LOW) * self.monitor.scale).ceil() as i32 }

    fn go(&mut self, g: &Gfx, time: u32, animate: bool) -> Result<()> {
        self.away = Away::Leaving;
        slide(&g.comp, &self.scene.root.cast()?, v3(0., -self.high() as f32), time, animate)
    }
    /// Out of sight, so only the edge keeps feeling the pointer. Nothing to do if the bar came back meanwhile.
    fn gone(&mut self) -> Result<()> {
        if self.away != Away::Leaving { return Ok(()) }
        self.away = Away::Yes;
        self.corner = apps::maximized_on(self.monitor.rect);
        self.fit();
        self.scene.root.SetIsVisible(false)
    }
    fn come(&mut self, g: &Gfx, time: u32, animate: bool) -> Result<()> {
        if self.away == Away::No { return Ok(()) }
        // Built out of sight, it hasn't slid there yet.
        if self.away == Away::Yes { slide(&g.comp, &self.scene.root.cast()?, v3(0., -self.high() as f32), 0, false)? }
        self.away = Away::No;
        self.fit();
        self.scene.root.SetIsVisible(true)?;
        slide(&g.comp, &self.scene.root.cast()?, v3(0., 0.), time, animate)
    }
    fn in_corner(&self, x: i32) -> bool { x >= self.monitor.free.width() - (CORNER * self.monitor.scale) as i32 }
    fn leave_corner(&mut self, on: bool) { if std::mem::replace(&mut self.corner, on) != on { self.fit() } }

    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y, s) = (x as f32, y as f32, self.monitor.scale);
        // The strip above the groups counts too, so throwing the pointer at the screen edge works.
        if y > (MARGIN + HEIGHT) * s { return None }
        self.buttons.iter().position(|b| x >= b.left && x < b.right && !b.quiet)
    }

    /// Redraws only the groups whose content changed.
    fn draw(&mut self, g: &Gfx, t: &Theme, all: &[(Side, Vec<Content>)], cards: bool) -> Result<()> {
        let s = self.monitor.scale;
        let full = self.monitor.free.width() as f32;
        let none = vec![];
        let wanted: Vec<&Vec<Content>> = self.groups.iter().map(|g| all.iter().find(|a| a.0 == g.side).map_or(&none, |a| &a.1)).collect();
        if self.groups.iter().zip(&wanted).all(|(g, w)| g.content == **w) { return Ok(()) }
        // From the right end inwards.
        let mut end = full - MARGIN * s;
        for (group, want) in self.groups.iter_mut().zip(wanted).rev() {
            let width = if want.is_empty() { 0. } else { (want.iter().map(|c| c.width(g, t.size.body * s, s)).sum::<f32>() + 2. * EDGE * s).ceil() };
            let left = match group.side { Side::Left => MARGIN * s, Side::Middle => ((full - width) / 2.).round(), _ => end - width };
            if !matches!(group.side, Side::Left | Side::Middle) && width > 0. { end = left - MARGIN * s }
            let (same, still) = (group.content == *want, (group.left, group.width) == (left, width));
            if same && still { continue }
            group.content = want.clone();
            (group.left, group.width) = (left, width);
            group.sheet.glass.root.SetIsVisible(!want.is_empty())?;
            let seen = !std::mem::replace(&mut group.empty, want.is_empty());
            if want.is_empty() { continue }
            let (w, h) = (group.width, HEIGHT * s);
            // Words change at once, and the glass follows. A group that just appeared has nothing to follow from.
            group.sheet.travel(g, [group.left, MARGIN * s, w, h], t.springs.place, seen && t.animate)?;
            if same { continue }
            group.picture.SetSize(v2(w, h))?;
            group.picture.SetBrush(&g.draw(w, h, |c| write(g, t, c, want, h, s))?)?;
        }
        // On a narrow screen the middle group gives way to the others.
        let gap = MARGIN * s;
        let (l, m) = (&self.groups[0], &self.groups[1]);
        let roomy = content::fits(l.left + l.width, (m.left, m.width), end + gap, gap);
        m.sheet.glass.root.SetIsVisible(roomy && !m.content.is_empty())?;
        self.buttons.clear();
        self.solid.clear();
        for group in self.groups.iter().filter(|g| !g.empty && (roomy || g.side != Side::Middle)) {
            self.solid.push(Rect::new(group.left as i32, 0, (group.left + group.width).ceil() as i32, ((MARGIN + HEIGHT) * s).ceil() as i32));
            let mut x = group.left + EDGE * s;
            for c in &group.content {
                let w = c.width(g, t.size.body * s, s);
                self.buttons.push(Button { part: c.part, label: c.label.clone(), left: x, right: x + w, quiet: c.part == Part::Name || c.part == Part::Playing && !cards });
                x += w;
            }
        }
        self.region();
        // What was under the pointer may have moved.
        self.lit = None;
        self.glow.SetIsVisible(false)?;
        self.tell();
        Ok(())
    }

    fn tell(&mut self) {
        let s = self.monitor.scale;
        let c: Vec<_> = self.buttons.iter().enumerate().map(|(i, b)| Control::new(
            i as u64 + 1, b.label.clone(), if b.quiet { Role::Label } else { Role::Button },
            Rect::new(b.left as i32, (MARGIN * s) as i32, b.right as i32, ((MARGIN + HEIGHT) * s) as i32),
        )).collect();
        self.access.set("Top bar", Role::Toolbar, &c, self.lit.map_or(0, |i| i as u64 + 1));
    }

    fn light(&mut self, g: &Gfx, t: &Theme, to: Option<usize>, keyboard: bool) -> Result<()> {
        if to == self.lit { return Ok(()) }
        self.lit = to;
        self.shine(g, t, keyboard)?;
        if keyboard { self.tell() }
        Ok(())
    }
    fn shine(&self, g: &Gfx, t: &Theme, keyboard: bool) -> Result<()> {
        let to = self.lit;
        self.glow.SetIsVisible(to.is_some())?;
        if let Some(b) = to.map(|i| &self.buttons[i]) {
            let s = self.monitor.scale;
            let (w, h) = (b.right - b.left, (HEIGHT - 2. * EDGE) * s);
            self.glow.SetOffset(v3(b.left, (MARGIN + EDGE) * s))?;
            self.glow.SetSize(v2(w, h))?;
            self.glow.SetBrush(&g.draw(w, h, |c| {
                let (all, r) = ([0., 0., w, h], h / 2.);
                if keyboard { paint::ring(c, t, all, r, s) } else { paint::lit(c, t, all, r, self.pressed.is_some(), s) }
            })?)?;
        }
        Ok(())
    }
}
impl Drop for Strip { fn drop(&mut self) { let _ = self.scene.root.Children().and_then(|c| c.RemoveAll()); } }

/// Everything on one group.
fn write(g: &Gfx, t: &Theme, c: &Canvas, want: &[Content], h: f32, s: f32) -> Result<()> {
    let mut x = EDGE * s;
    for p in want {
        let wide = p.width(g, t.size.body * s, s);
        let mut at = x + Content::PAD * s;
        if p.part == Part::Activities {
            // GNOME 45+ pill + dot Activities indicator
            c.fill([at, h / 2. - 2.5 * s, 16. * s, 5. * s], 2.5 * s, t.text)?;
            c.fill([at + 20. * s, h / 2. - 2.5 * s, 5. * s, 5. * s], 2.5 * s, t.text2)?;
        }
        if p.part == Part::Menu {
            for row in [-3.5, 3.5] {
                let wave: Vec<[f32; 2]> = (0..=24).map(|i| { let u = i as f32 / 24.; [at + (1. + u * 15.) * s, h / 2. + (row - 2. * (u * std::f32::consts::TAU * 1.5).sin()) * s] }).collect();
                c.line(&wave, 1.7 * s, t.text)?;
            }
        }
        let playing = p.part == Part::Playing;
        if let Some(cover) = &p.cover {
            let d = (COVER * s).round();
            let left = x + 3. * s;
            c.picture(&cover.pixels, cover.size, [left.round(), ((h - d) / 2.).round(), d, d], d / 2.)?;
            at = left + d + 7. * s - 2. * s;
        }
        if !p.faces.is_empty() {
            let d = (FACE * s).round();
            // The newest is on top.
            for (n, face) in p.faces.iter().enumerate().rev() {
                let (l, top) = ((at + n as f32 * OVER * s).round(), ((h - d) / 2.).round());
                match face { Some(f) => c.picture(&f.pixels, f.size, [l, top, d, d], t.radius.small * 0.7 * s)?, None => c.fill([l, top, d, d], d / 2., t.accent)? }
            }
            at += (FACE + OVER * (p.faces.len() - 1) as f32 + 6.) * s;
        }
        if !p.icon.is_empty() {
            c.text(p.icon, Font::Icon, ICON * s, [at, 0., (ICON + 2.) * s, h], Align::Center, t.text)?;
            at += (ICON + 2. + if p.text.is_empty() { 0. } else { 6. }) * s;
        }
        let ((one, two), (a, b), px) = (p.fonts(), p.texts(g, t.size.body * s, s), t.size.body * s);
        if a > 0. { c.text(&p.text, one, px, [at, 0., a + 1., h], Align::Left, if p.part == Part::Clock { t.text2 } else { t.text })?; at += a + Content::BETWEEN * s }
        if b > 0. { c.text(&p.aside, two, px, [at, 0., b + 1., h], Align::Left, if playing { t.text2 } else { t.text })? }
        x += wide;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform::notes::Note;
    use platform::status::{Battery, Cover, Media, Network, Volume};
    use platform::theme::System;
    use std::sync::Arc;

    #[test]
    fn it_hides_and_comes_back() {
        let Some(session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let t = Theme::new(&System { dark: true, accent: [0, 120, 212], transparency: false, animations: false, energy_saver: false, contrast: None, wall: None }, &Settings::default());
        let dir = std::env::temp_dir().join(format!("bar-test-{}", std::process::id()));
        let screen = platform::shell::monitors()[0];
        let mut set = Settings::default(); set.bar.hide = true;
        let mut b = Bar::new(Rc::new(Gfx::new().unwrap()), Worker::start(&dir), Watch::start(), session.id(), t, set, &[screen]).unwrap();
        let win = b.strips[0].input.id();
        let high = |b: &Bar| b.strips[0].input.area().height();
        let does = |b: &mut Bar, all: &[Event]| { for e in all { b.handle(e).unwrap() } b.strips[0].away };
        let (rests, leaves) = (|| Event::Move { win, x: 300, y: 0 }, || Event::Leave { win });
        let gone = [Event::Timer(TIMER_GO), Event::Timer(TIMER_GONE)];
        assert_eq!((b.strips[0].away, high(&b) > 30), (Away::No, true), "it shows itself after starting");
        assert!(b.is_out(screen.rect));
        assert_eq!((does(&mut b, &gone), high(&b)), (Away::Yes, FEELER));
        assert!(!b.is_out(screen.rect));
        assert_eq!(does(&mut b, &[rests()]), Away::Yes, "not at once");
        assert_eq!(does(&mut b, &[leaves(), Event::Timer(TIMER_COME)]), Away::Yes, "the pointer only passed by");
        assert_eq!(does(&mut b, &[rests(), Event::Timer(TIMER_COME)]), Away::No);
        assert!(high(&b) > 30);
        assert_eq!(does(&mut b, &gone), Away::No, "the pointer is on it");
        assert_eq!(does(&mut b, &[leaves(), Event::Timer(TIMER_GO)]), Away::Leaving);
        assert_eq!(does(&mut b, &[rests(), Event::Timer(TIMER_GONE)]), Away::No, "it turns round on its way out");
        does(&mut b, &[leaves()]);
        assert_eq!(does(&mut b, &gone), Away::Yes);
        // A card is open below it.
        b.keep(Some(screen.rect));
        assert_eq!(does(&mut b, &[Event::Timer(TIMER_COME)]), Away::No);
        assert_eq!(does(&mut b, &gone), Away::No);
        b.keep(None);
        assert_eq!(does(&mut b, &gone), Away::Yes);
    }

    #[test]
    fn between_its_groups_clicks_reach_the_app_behind() {
        let Some(session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let t = Theme::new(&System { dark: true, accent: [0, 120, 212], transparency: false, animations: false, energy_saver: false, contrast: None, wall: None }, &Settings::default());
        let dir = std::env::temp_dir().join(format!("bar-gap-test-{}", std::process::id()));
        let screen = platform::shell::monitors()[0];
        for hide in [true, false] {
            let mut set = Settings::default();
            set.bar.hide = hide;
            let mut b = Bar::new(Rc::new(Gfx::new().unwrap()), Worker::start(&dir), Watch::start(), session.id(), t.clone(), set, &[screen]).unwrap();
            let takes = |b: &Bar, x: i32, y: i32| b.strips[0].input.takes(x, y);
            let s = &b.strips[0];
            let (first, last) = (&s.groups[0], &s.groups[4]);
            let y = ((MARGIN + HEIGHT / 2.) * screen.scale) as i32;
            let (menu, clock) = ((first.left + first.width / 2.) as i32, (last.left + last.width / 2.) as i32);
            let gap = (first.left + first.width) as i32 + 40;
            assert!(takes(&b, menu, y) && takes(&b, clock, y), "the groups take clicks");
            assert!(takes(&b, menu, 0), "also at the edge above them");
            assert!(!takes(&b, gap, y), "between them is the app behind");
            assert!(!takes(&b, menu, s.high() - 1), "the shadow takes nothing");
            assert_eq!(takes(&b, gap, 0), hide, "only one that hides itself feels the edge");
            if hide {
                for e in [Event::Timer(TIMER_GO), Event::Timer(TIMER_GONE)] { b.handle(&e).unwrap() }
                assert!(takes(&b, gap, 0) && !takes(&b, menu, y), "hidden, it only feels the edge");
                b.come(0).unwrap();
                assert!(takes(&b, menu, y) && !takes(&b, gap, y), "back again");
            }
        }
    }

    /// Draws the bar into `target/pictures`, without a window: cargo test -p bar pictures -- --ignored
    #[test]
    #[ignore = "makes pictures to look at"]
    fn pictures() {
        let _session = platform::window::start().unwrap().expect("another copy is running");
        let (g, s, wide) = (Gfx::new().unwrap(), 1.5, 1280.);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&dir).unwrap();
        let plain = |c: [u8; 3]| Arc::new(Cover { size: (64, 64), pixels: [c[0], c[1], c[2], 255].repeat(64 * 64) });
        let note = |app: &str, c| Note { id: 0, app: shell_core::apps::App::new(app, None, None), icon: Some(plain(c)), title: String::new(), text: String::new(), at: 0, ..Default::default() };
        let notes = Notes::On(vec![note("Mail", [200, 120, 40]), note("Chat", [90, 180, 60]), note("News", [60, 60, 210])]);
        let status = Status {
            network: Network::Wifi { bars: 4, internet: true }, volume: Some(Volume { percent: 38, muted: false }), battery: Some(Battery { percent: 79, plugged_in: false }),
            media: Some(Media { title: "Low Water".into(), artist: "The Tidelines".into(), playing: true, cover: Some(plain([40, 70, 214])), ..Default::default() }), ..Default::default()
        };
        for dark in [true, false] {
            let t = Theme::new(&System { dark, accent: [0, 120, 212], transparency: false, animations: true, energy_saver: false, contrast: None, wall: None }, &Settings::default());
            let all = groups("Notes", &status, "Sat 26 Dec   9:41", true, &notes);
            let (w, h) = ((wide * s) as u32, (BELOW * s) as u32);
            let px = g.pixels(w, h, |c| {
                c.fill([0., 0., w as f32, h as f32], 0., [0.3, 0.45, 0.5, 1.])?;
                let mut end = w as f32 - MARGIN * s;
                for (side, want) in all.iter().rev() {
                    let width = want.iter().map(|c| c.width(&g, t.size.body * s, s)).sum::<f32>() + 2. * EDGE * s;
                    let left = match side { Side::Left => MARGIN * s, Side::Middle => (w as f32 - width) / 2., _ => { end -= width + MARGIN * s; end + MARGIN * s } };
                    c.fill([left, MARGIN * s, width, HEIGHT * s], HEIGHT / 2. * s, t.solid)?;
                    c.at([left.round(), MARGIN * s], |c| write(&g, &t, c, want, HEIGHT * s, s))?;
                }
                Ok(())
            }).unwrap();
            let mut f = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, w, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] { f.extend(v.to_le_bytes()) }
            f.extend(px);
            std::fs::write(dir.join(format!("Bar-{}.bmp", if dark { "dark" } else { "light" })), f).unwrap();
        }
    }
}
