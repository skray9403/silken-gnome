//! The window overview: every open window as a live picture, on the monitor it belongs to.
//!
//! Windows draws the live pictures above everything else in our window. Titles and buttons
//! therefore go beside a picture, never on it.
//!
//! It opens in two ways. To browse, it stays until something is chosen, and typing narrows it down. While
//! switching, it is there as long as Alt is held, and letting go chooses. Alt needs no hook: our window has
//! the keyboard, so Windows tells it.
#![forbid(unsafe_code)]
mod screen;

use platform::gfx::Gfx;
use platform::shell::Monitor;
use platform::system::Desktop;
use platform::window::{alt_down, cancel_timer, timer};
use platform::worker::{Job, Worker};
use platform::{Event, Key, Result, Value, WinId, apps};
use screen::Screen;
use shell_core::apps::{App, Handle, Window};
use shell_core::overview::{Area, Way, keep_order, matches, toward};
use std::{collections::HashMap, rc::Rc};
use ui::Theme;
use ui::motion::fade;

const TIMER_GONE: usize = 50;
const TIMER_ASK: usize = 51;
const TIMER_REVEAL: usize = 52;
pub const HOTKEY: i32 = 5;
/// While Alt is held: to the next window, and back.
pub const NEXT: i32 = 6;
pub const PREVIOUS: i32 = 7;
/// Whoever lets go of Alt sooner only wants the window before this one, and sees nothing flash by.
const BRIEF: u32 = 90;

/// Icons by app and size.
type Icons = HashMap<(String, u32), platform::comp::CompositionSurfaceBrush>;

/// One window, as shown.
struct Tile {
    window: Handle,
    title: String,
    app: App,
    minimized: bool,
    /// The monitor it is on, and its place there.
    screen: usize,
    at: usize,
}

/// What the pointer or the keyboard is on: a window, or the button that closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot { tile: usize, close: bool }

/// Requests sent from Overview back to the shell.
pub enum Request {
    /// Hand off typed text to Launcher when no open window matches (or on Ctrl+Enter).
    Search(String, Handle),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer { Stay, /** Leave without choosing. */ Back, Choose(Handle), Close(Handle), Search, Desktop(Desktop) }

struct Open {
    /// The first one takes the keyboard.
    screens: Vec<Screen>,
    /// In reading order, monitor by monitor.
    tiles: Vec<Tile>,
    order: Vec<Handle>,
    /// The monitor where each window was first shown. It stays there.
    homes: HashMap<Handle, usize>,
    typed: String,
    /// Open only as long as Alt is held.
    held: bool,
    /// Can't be seen yet.
    waiting: bool,
    filled: bool,
    lit: Option<Spot>,
    keyboard: bool,
    pressed: Option<Option<Spot>>,
    ws_pressed: Option<Desktop>,
    /// The app that gets the keyboard back.
    back: Handle,
}

pub struct Overview {
    g: Rc<Gfx>,
    worker: Worker,
    control: WinId,
    theme: Theme,
    monitors: Vec<Monitor>,
    windows: Vec<Window>,
    /// Windows in the order they were last in front.
    recent: Vec<Handle>,
    icons: Icons,
    open: Option<Open>,
    /// Fading out.
    closing: Vec<Screen>,
    /// Told to close, but it may first ask about unsaved work.
    asked: Option<Handle>,
    out: Vec<Request>,
}

impl Overview {
    pub fn new(g: Rc<Gfx>, worker: Worker, control: WinId, theme: Theme, monitors: &[Monitor]) -> Self {
        worker.send(Job::ListWindows);
        Self { g, worker, control, theme, monitors: monitors.to_vec(), windows: vec![], recent: vec![], icons: HashMap::new(), open: None, closing: vec![], asked: None, out: vec![] }
    }
    pub fn requests(&mut self) -> Vec<Request> { std::mem::take(&mut self.out) }

    /// Call when a setting, the look or the monitors changed. If that concerns the open overview, it closes.
    pub fn update(&mut self, theme: Theme, monitors: &[Monitor]) {
        if self.theme == theme && self.monitors.len() == monitors.len() && self.monitors.iter().zip(monitors).all(|(a, b)| a.same(b)) { return }
        (self.theme, self.monitors, self.open) = (theme, monitors.to_vec(), None);
        self.icons.clear();
        self.closing.clear();
    }

    /// Opens on every monitor, or closes. The one that contains `here` takes the keyboard. `back` is the app to return to.
    pub fn toggle(&mut self, here: (i32, i32), back: Handle, keyboard: bool) -> Result<()> {
        if self.open.is_some() { return self.leave(true) }
        self.open(here, back, false)?;
        let Some(o) = &mut self.open else { return Ok(()) };
        if keyboard { let first = o.start(); o.light(first, true)? }
        Ok(())
    }

    /// Goes to the next window, or the one before. Opens first if needed, and then stays only while Alt is held.
    pub fn step(&mut self, here: (i32, i32), back: Handle, by: isize) -> Result<()> {
        if let Some(o) = &mut self.open { return o.hop(by) }
        self.open(here, back, true)?;
        let Some(o) = &mut self.open else { return Ok(()) };
        let first = o.start().filter(|s| o.tiles[s.tile].window == back);
        o.light(first, true)?;
        o.hop(by)?;
        // If Alt went up before the keyboard was ours, nobody told us.
        if !alt_down() { return self.let_go() }
        timer(self.control, TIMER_REVEAL, BRIEF);
        Ok(())
    }
    fn let_go(&mut self) -> Result<()> {
        let to = self.open.as_ref().and_then(|o| o.lit.map(|l| o.tiles[l.tile].window));
        if let Some(w) = to { apps::focus(w) }
        self.leave(to.is_none())
    }

    fn open(&mut self, here: (i32, i32), back: Handle, held: bool) -> Result<()> {
        self.closing.clear();
        // The list may be a moment old. A new one is on its way.
        self.worker.send(Job::ListWindows);
        self.icons.retain(|k, _| self.windows.iter().any(|w| w.app.key == k.0));
        let mut o = Open::build(&self.g, &self.theme, &self.monitors, here, back, held)?;
        o.fill(&self.g, &self.theme, &self.ranked(back), &self.icons)?;
        self.ask_for_icons(&o);
        for s in o.screens.iter_mut().rev() { s.show(&self.theme)? }
        self.open = Some(o);
        Ok(())
    }

    /// The windows, the one in front first and then by when they were last used.
    /// Windows' own order starts with those that always stay on top, used or not.
    fn ranked(&self, back: Handle) -> Vec<Window> {
        let mut all = self.windows.clone();
        all.sort_by_key(|w| (w.handle != back, self.recent.iter().position(|h| *h == w.handle).unwrap_or(usize::MAX)));
        all
    }

    fn ask_for_icons(&self, o: &Open) {
        let mut asked: Vec<(&str, u32)> = vec![];
        for t in &o.tiles {
            for size in o.screens[t.screen].icons(t.at) {
                if self.icons.contains_key(&(t.app.key.clone(), size)) || asked.contains(&(&t.app.key, size)) { continue }
                asked.push((&t.app.key, size));
                self.worker.send(Job::Icon(t.app.clone(), size));
            }
        }
    }

    fn leave(&mut self, give_back: bool) -> Result<()> {
        let Some(o) = self.open.take() else { return Ok(()) };
        for id in [TIMER_ASK, TIMER_REVEAL] { cancel_timer(self.control, id) }
        self.asked = None;
        if give_back && o.back != 0 && !apps::minimized(o.back) { apps::focus(o.back) }
        if self.theme.animate && !o.waiting {
            for mut s in o.screens { s.empty(); fade(&self.g.comp, &s.root()?, 0., self.theme.time.close)?; self.closing.push(s) }
            timer(self.control, TIMER_GONE, self.theme.time.close + 10);
        }
        Ok(())
    }

    pub fn handle(&mut self, e: &Event) -> Result<()> {
        match e {
            Event::Foreground => {
                if let Some((h, false)) = apps::front() { self.recent.retain(|r| *r != h); self.recent.insert(0, h) }
                return Ok(());
            }
            Event::Timer(TIMER_REVEAL) => {
                let Some(o) = &mut self.open else { return Ok(()) };
                o.waiting = false;
                for s in o.screens.iter_mut().rev() { s.reveal(&self.theme)? }
                return Ok(());
            }
            Event::WindowList(w) => {
                self.windows = w.clone();
                self.recent.retain(|h| w.iter().any(|w| w.handle == *h));
                let all = self.ranked(self.open.as_ref().map_or(0, |o| o.back));
                let Some(o) = &mut self.open else { return Ok(()) };
                if o.fill(&self.g, &self.theme, &all, &self.icons)? { let o = self.open.as_ref().unwrap(); self.ask_for_icons(o) }
                return Ok(());
            }
            Event::Icon { app, size, pixels, dressed: None } => {
                let Some(o) = &self.open else { return Ok(()) };
                let wanted = |t: &Tile| t.app.key == app.key && o.screens[t.screen].icons(t.at).any(|i| i == *size);
                if !o.tiles.iter().any(wanted) { return Ok(()) }
                let brush = self.g.image(*size, pixels)?;
                for t in o.tiles.iter().filter(|t| wanted(t)) { o.screens[t.screen].set_icon(t.at, *size, &brush)? }
                self.icons.insert((app.key.clone(), *size), brush);
                return Ok(());
            }
            Event::Timer(TIMER_GONE) => { self.closing.clear(); return Ok(()) }
            Event::Timer(TIMER_ASK) => {
                // A question in a window of its own would stay hidden behind us.
                if let Some(w) = self.asked.take().filter(|w| apps::asking(*w)) { apps::focus(w); return self.leave(false) }
                return Ok(());
            }
            _ => {}
        }
        let Some(o) = &mut self.open else { return Ok(()) };
        let main = o.screens[0].id();
        if o.held && matches!(e, Event::AltUp { win } if *win == main) { return self.let_go() }
        if let Some(typed) = o.typing(e) {
            let back = o.back;
            let all = self.ranked(back);
            let Some(o) = &mut self.open else { return Ok(()) };
            o.find(&self.g, &self.theme, typed, &all, &self.icons)?;
            let handoff = {
                let o = self.open.as_ref().unwrap();
                (o.tiles.is_empty() && !o.typed.trim().is_empty()).then(|| (o.typed.clone(), o.back))
            };
            if let Some((query, back)) = handoff {
                self.leave(false)?;
                self.out.push(Request::Search(query, back));
                return Ok(());
            }
            let o = self.open.as_ref().unwrap();
            self.ask_for_icons(o);
            return Ok(());
        }
        if matches!(e, Event::Deactivated { win } if *win == main) { return self.leave(false) }
        match o.handle(e)? {
            Answer::Stay => Ok(()),
            Answer::Back => self.leave(true),
            // First the other app, while we still have the right to choose who is in front.
            Answer::Choose(w) => { apps::focus(w); self.leave(false) }
            Answer::Close(w) => {
                apps::close(w);
                self.asked = Some(w);
                timer(self.control, TIMER_ASK, 600);
                Ok(())
            }
            Answer::Search => {
                let handoff = self.open.as_ref().map(|o| (o.typed.clone(), o.back));
                self.leave(false)?;
                if let Some((query, back)) = handoff {
                    self.out.push(Request::Search(query, back));
                }
                Ok(())
            }
            Answer::Desktop(action) => {
                self.leave(false)?;
                platform::system::desktop(action);
                Ok(())
            }
        }
    }
}

impl Open {
    /// Makes the windows, without showing them.
    fn build(g: &Gfx, t: &Theme, monitors: &[Monitor], here: (i32, i32), back: Handle, held: bool) -> Result<Self> {
        let mut m = monitors.to_vec();
        m.sort_by_key(|m| !m.rect.contains(here.0, here.1));
        let screens = m.iter().enumerate().map(|(i, m)| Screen::new(g, t, *m, i == 0, held)).collect::<Result<Vec<_>>>()?;
        Ok(Self { screens, tiles: vec![], order: vec![], homes: HashMap::new(), typed: String::new(), held, waiting: held, filled: false, lit: None, keyboard: false, pressed: None, ws_pressed: None, back })
    }

    /// Shows these windows, reusing pictures that are already there. Returns whether anything changed.
    fn fill(&mut self, g: &Gfx, t: &Theme, windows: &[Window], icons: &Icons) -> Result<bool> {
        // Windows you can see come first, most recent first. Minimised ones follow.
        let mut now: Vec<&Window> = windows.iter().collect();
        now.sort_by_key(|w| w.minimized);
        let order = keep_order(&self.order, &now.iter().map(|w| w.handle).collect::<Vec<_>>());
        let old = self.lit.map(|l| (l, self.tiles[l.tile].window, l.tile));
        let mut on: Vec<Vec<&Window>> = vec![vec![]; self.screens.len()];
        for h in &order {
            let w = windows.iter().find(|w| w.handle == *h).unwrap();
            let home = self.homes.get(h).copied().unwrap_or_else(|| self.nearest(*h));
            self.homes.insert(*h, home);
            if matches(&self.typed, &w.title, &w.app.name) { on[home].push(w) }
        }
        self.order = order;
        let same = self.filled && self.tiles.len() == on.iter().map(Vec::len).sum::<usize>()
            && self.tiles.iter().all(|x| on[x.screen].get(x.at).is_some_and(|w| (w.handle, w.minimized, &w.title) == (x.window, x.minimized, &x.title)));
        if same { return Ok(false) }
        self.filled = true;
        let none = on.iter().all(Vec::is_empty).then_some(if self.typed.is_empty() { "No open windows" } else { screen::NOTHING });
        self.tiles.clear();
        for (i, (s, list)) in self.screens.iter_mut().zip(&on).enumerate() {
            s.fill(g, t, list, icons, none.filter(|_| i == 0))?;
            self.tiles.extend(list.iter().enumerate().map(|(at, w)| Tile { window: w.handle, title: w.title.clone(), app: w.app.clone(), minimized: w.minimized, screen: i, at }));
        }
        // If the chosen window is gone, its neighbour takes over, so several can be closed in a row.
        (self.lit, self.pressed) = (None, None);
        for s in &self.screens { s.light(None, self.keyboard)? }
        let next = old.and_then(|(l, w, at)| match self.tiles.iter().position(|x| x.window == w) {
            Some(tile) => Some(Spot { tile, ..l }),
            None => (!self.tiles.is_empty() && self.keyboard).then(|| Spot { tile: at.min(self.tiles.len() - 1), close: false }),
        });
        if next.is_some() { self.light(next, self.keyboard)? } else { self.tell() }
        Ok(true)
    }

    fn nearest(&self, h: Handle) -> usize {
        let r = apps::place(h);
        let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let far = |m: &Monitor| { let gap = |v: i32, a: i32, b: i32| (a - v).max(v - b + 1).max(0) as i64; gap(x, m.rect.left, m.rect.right).pow(2) + gap(y, m.rect.top, m.rect.bottom).pow(2) };
        (0..self.screens.len()).min_by_key(|i| far(&self.screens[*i].monitor)).unwrap_or(0)
    }

    /// The keyboard starts on the window that was in front.
    fn start(&self) -> Option<Spot> {
        let tile = self.tiles.iter().position(|t| t.window == self.back).or((!self.tiles.is_empty()).then_some(0))?;
        Some(Spot { tile, close: false })
    }

    /// Goes through the windows in the order they were last used, whichever monitor they are on.
    fn hop(&mut self, by: isize) -> Result<()> {
        let all: Vec<usize> = self.order.iter().filter_map(|h| self.tiles.iter().position(|t| t.window == *h)).collect();
        if all.is_empty() { return Ok(()) }
        // If nothing is chosen, as when the desktop was in front, it begins at an end.
        let at = self.lit.and_then(|l| all.iter().position(|t| *t == l.tile)).map_or(if by > 0 { -1 } else { all.len() as isize }, |i| i as isize);
        self.light(Some(Spot { tile: all[(at + by).rem_euclid(all.len() as isize) as usize], close: false }), true)
    }

    /// What the text becomes, if this event is about typing.
    fn typing(&self, e: &Event) -> Option<String> {
        if self.held { return None }
        let main = self.screens[0].id();
        let to = match e {
            Event::Typed { win, text } if *win == main => format!("{}{text}", self.typed).trim_start().chars().take(60).collect(),
            Event::Key { win, key: Key::Back, with } if *win == main => { let mut t = self.typed.clone(); if with.ctrl { t.clear() } else { t.pop(); } t }
            // The first Esc brings all windows back.
            Event::Key { win, key: Key::Escape, .. } if *win == main && !self.typed.is_empty() => String::new(),
            Event::Set { win, id: screen::FIELD, value: Value::Text(t) } if *win == main => t.clone(),
            _ => return None,
        };
        Some(to)
    }
    fn find(&mut self, g: &Gfx, t: &Theme, typed: String, windows: &[Window], icons: &Icons) -> Result<()> {
        if typed == self.typed { return Ok(()) }
        self.typed = typed;
        self.screens[0].typed(g, t, &self.typed)?;
        self.fill(g, t, windows, icons)?;
        let best = if self.typed.is_empty() { self.start() } else { self.order.iter().find_map(|h| self.tiles.iter().position(|t| t.window == *h)).map(|tile| Spot { tile, close: false }) };
        self.light(best, true)?;
        self.tell();
        Ok(())
    }

    /// Every window's place across all monitors.
    fn places(&self) -> Vec<Area> { self.tiles.iter().map(|t| self.screens[t.screen].place(t.at)).collect() }

    fn light(&mut self, to: Option<Spot>, keyboard: bool) -> Result<()> {
        if (to, keyboard) == (self.lit, self.keyboard) { return Ok(()) }
        let told = keyboard || self.keyboard;
        (self.lit, self.keyboard) = (to, keyboard);
        for (i, s) in self.screens.iter().enumerate() {
            s.light(to.filter(|l| self.tiles[l.tile].screen == i).map(|l| (self.tiles[l.tile].at, l.close)), keyboard)?;
        }
        if told { self.tell() }
        Ok(())
    }

    fn at(&self, win: WinId, x: i32, y: i32) -> Option<Spot> {
        let screen = self.screens.iter().position(|s| s.id() == win)?;
        let (at, close) = self.screens[screen].at(x, y)?;
        Some(Spot { tile: self.tiles.iter().position(|t| (t.screen, t.at) == (screen, at))?, close })
    }

    /// Tab goes through every window and its close button.
    fn step(&mut self, by: isize) -> Result<()> {
        let n = self.tiles.len() as isize * 2;
        if n == 0 { return Ok(()) }
        let at = self.lit.map_or(if by > 0 { -1 } else { n }, |l| l.tile as isize * 2 + l.close as isize);
        let to = (at + by).rem_euclid(n);
        self.light(Some(Spot { tile: to as usize / 2, close: to % 2 == 1 }), true)
    }

    fn arrow(&mut self, way: Way) -> Result<()> {
        let to = match self.lit {
            None => self.start(),
            Some(l) => {
                // At the end of a row, Left and Right go on in reading order.
                let next = match way { Way::Right => Some(l.tile + 1), Way::Left => l.tile.checked_sub(1), _ => None };
                toward(&self.places(), l.tile, way).or(next.filter(|n| *n < self.tiles.len())).map(|tile| Spot { tile, close: false }).or(self.lit)
            }
        };
        self.light(to, true)
    }

    fn press(&self, at: Option<Spot>) -> Answer {
        match at { None => Answer::Back, Some(Spot { tile, close: false }) => Answer::Choose(self.tiles[tile].window), Some(Spot { tile, close: true }) => Answer::Close(self.tiles[tile].window) }
    }

    fn handle(&mut self, e: &Event) -> Result<Answer> {
        match *e {
            Event::Move { win, x, y } => {
                let Some(s) = self.screens.iter_mut().find(|s| s.id() == win) else { return Ok(Answer::Stay) };
                // We open under a resting pointer. Only real movement takes over from the keyboard.
                if s.pointer.moved(x, y) { let at = self.at(win, x, y); if at.is_some() || !self.held { self.light(at, false)? } }
            }
            Event::Leave { win } if self.screens.iter().any(|s| s.id() == win) && !self.keyboard && !self.held => { self.pressed = None; self.light(None, false)? }
            Event::Down { win, x, y } if self.screens.iter().any(|s| s.id() == win) => {
                if win == self.screens[0].id() && let Some(d) = self.screens[0].desktop_at(x, y) {
                    self.ws_pressed = Some(d);
                    self.pressed = None;
                    return Ok(Answer::Stay);
                }
                self.ws_pressed = None;
                let at = self.at(win, x, y);
                self.light(at, false)?;
                self.pressed = Some(at);
            }
            Event::Up { win, x, y } if self.screens.iter().any(|s| s.id() == win) => {
                if let Some(was) = self.ws_pressed.take() {
                    if win == self.screens[0].id() && self.screens[0].desktop_at(x, y) == Some(was) {
                        return Ok(Answer::Desktop(was));
                    }
                    return Ok(Answer::Stay);
                }
                let at = self.at(win, x, y);
                if self.pressed.take() == Some(at) { return Ok(self.press(at)) }
            }
            Event::Close { win } if self.screens.iter().any(|s| s.id() == win) => return Ok(Answer::Back),
            Event::Access { win, id, focus } if id > 0 && self.screens.iter().any(|s| s.id() == win) => {
                let spot = Spot { tile: (id as usize - 1) / 2, close: id.is_multiple_of(2) };
                if spot.tile >= self.tiles.len() { return Ok(Answer::Stay) }
                if focus { self.light(Some(spot), true)? } else { return Ok(self.press(Some(spot))) }
            }
            Event::Key { win, key, with } if win == self.screens[0].id() => match key {
                Key::Escape => return Ok(Answer::Back),
                Key::Enter if with.ctrl && !self.typed.trim().is_empty() => return Ok(Answer::Search),
                Key::Enter => if let Some(l) = self.lit { return Ok(self.press(Some(l))) },
                Key::Delete => if let Some(l) = self.lit { return Ok(self.press(Some(Spot { close: true, ..l }))) },
                Key::Tab => self.step(if with.shift { -1 } else { 1 })?,
                Key::Left if with.ctrl => return Ok(Answer::Desktop(Desktop::Previous)),
                Key::Right if with.ctrl => return Ok(Answer::Desktop(Desktop::Next)),
                Key::Left => self.arrow(Way::Left)?,
                Key::Right => self.arrow(Way::Right)?,
                Key::Up => self.arrow(Way::Up)?,
                Key::Down => self.arrow(Way::Down)?,
                Key::Home | Key::End if !self.tiles.is_empty() => {
                    let tile = if key == Key::Home { 0 } else { self.tiles.len() - 1 };
                    self.light(Some(Spot { tile, close: false }), true)?
                }
                _ => {}
            },
            _ => {}
        }
        Ok(Answer::Stay)
    }

    /// The window with the keyboard describes everything, because focus can be on any monitor. The others describe their own part.
    fn tell(&mut self) {
        let all: Vec<_> = self.tiles.iter().enumerate().map(|(i, t)| {
            let name = if t.app.name.is_empty() || t.title.contains(&t.app.name) { t.title.clone() } else { format!("{}, {}", t.title, t.app.name) };
            screen::Said { id: i as u64 * 2 + 1, name: if t.minimized { format!("{name}, minimised") } else { name }, screen: t.screen, place: self.screens[t.screen].place(t.at), button: self.screens[t.screen].button_place(t.at) }
        }).collect();
        let focus = self.lit.filter(|_| self.keyboard).map_or(0, |l| l.tile as u64 * 2 + 1 + l.close as u64);
        for (i, s) in self.screens.iter_mut().enumerate() { s.tell(&all, (i != 0).then_some(i), if i == 0 { focus } else { 0 }, &self.typed) }
    }
}

#[cfg(test)]
mod tests;
