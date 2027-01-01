//! The Control Center and its pages, the music card, the calendar, and the notifications. One panel at a time.
//! They always show what Windows reports, never what we hope a click did.
#![forbid(unsafe_code)]
mod content;
mod draw;
mod nearby;

use content::{Answer, Facts, Held, Item, Look, Part, Sent, level, there};
pub use content::View;
use nearby::{List, Step};
use platform::access::{Access, Control, Role};
use platform::comp::*;
use platform::gfx::{Font, Gfx, Scene};
use platform::nearby::Nearby;
use platform::notes::{Listener, Note, Notes};
use platform::radio::Air;
use platform::shell::Monitor;
use platform::status::{Cover, Status, Want, Watch};
use platform::window::{Keys, Kind, Surface, cancel_timer, timer};
use platform::worker::{Job, Worker};
use platform::{Event, Interface, Key, Rect, Result, Value, WinId, With, apps, clipboard, system};
use shell_core::apps::{App, Handle};
use shell_core::edit::{Go, Line};
use shell_core::notch::{News, power};
use shell_core::panel::{step, value_at};
use shell_core::pointer::Pointer;
use shell_core::tiles::{self, Tile};
use shell_core::toast::Button;
use std::{collections::HashMap, rc::Rc, sync::Arc};
use ui::motion::{fade, v2, v3};
use ui::{Glass, Sheet, Theme, glass::ROOM as SHADE, paint, player, text::edit};

const TIMER_SETTLE: usize = 40;
const TIMER_GONE: usize = 41;
const TIMER_WARM: usize = 42;
/// Moves the time of a track. Runs only while the music card is open and something plays.
const TIMER_SECOND: usize = 43;
const TIMER_COPIED: usize = 44;
const TIMER_POP: usize = 45;
/// How long a new notification stays, and how much longer once the pointer has left it.
const STAYS: u32 = 7000;
const LINGERS: u32 = 2500;
pub const HOTKEY: i32 = 4;
/// Distance from the edges of the screen.
const MARGIN: f32 = 8.;
/// Room for the shadow: left, top, right, bottom. Small at the top, so the bar above stays clickable.
const ROOM: [f32; 4] = [SHADE, 8., SHADE, SHADE];
/// How much one key press or wheel notch moves a slider.
const STEP: i32 = 2;
/// Icons of apps, at 100% scaling.
const ICON: f32 = 30.;

/// Something only the app can do.
pub enum Request { /** Our own look, dark or light. */ Dark(bool), /** Show notifications, which needs the user's permission. */ Notes, /** The tiles the user wants. */ Tiles(Vec<Tile>) }

/// What it starts with.
pub struct Shown { pub theme: Theme, pub notes: Notes, pub tiles: Vec<Tile> }

/// Something that an app was told, until it has answered.
struct Told { id: u32, /** What was written. */ text: String, /** Start this if it can't be told. */ or: Option<App> }

/// Where to open, and what to go back to.
#[derive(Clone, Copy, Debug)]
pub struct Place { pub view: View, pub monitor: Monitor, /** Free space above the panel, such as the top bar. */ pub top: f32, pub keyboard: bool, /** The app that gets the keyboard back. */ pub back: Handle, /** Where across the screen it was asked for, if with a button. The panel opens below it. */ pub from: Option<i32> }

struct Panel {
    surface: Surface,
    _scene: Scene,
    access: Access,
    sheet: Sheet,
    place: Place,
    /// Width of the panel, and where its left edge is on the screen, in physical pixels.
    wide: f32,
    left: i32,
    items: Vec<Item>,
    pictures: Vec<SpriteVisual>,
    glow: SpriteVisual,
    lit: Option<Part>,
    keyboard: bool,
    pressed: Option<Part>,
    /// The slider being dragged.
    drag: Option<Part>,
    pointer: Pointer,
    /// The keyboard is in the text field.
    typing: bool,
    /// Another window came to the front while Windows was asking the user something.
    away: bool,
}

pub struct ControlCenter {
    g: Rc<Gfx>,
    worker: Worker,
    watch: Watch,
    listener: Listener,
    control: WinId,
    theme: Theme,
    status: Status,
    notes: Notes,
    /// Icons of the apps that play sound, for the scaling they were asked for.
    icons: HashMap<String, Arc<Cover>>,
    asked: Vec<String>,
    /// How many months the calendar is away from this one.
    month: i32,
    copied: bool,
    /// Where "Back" leads.
    before: View,
    panel: Option<Panel>,
    /// Fading out.
    closing: Option<Panel>,
    held: Held,
    /// Part of a wheel step, from touchpads that scroll finely.
    wheel: f32,
    /// The networks or devices, while their page is open. Looking around ends with it.
    list: Option<(List, Nearby)>,
    tiles: Vec<Tile>,
    /// How many rows they are scrolled.
    top: usize,
    /// The notification that came by itself.
    pop: Option<Note>,
    answer: Option<Answer>,
    /// Answers that were begun, for as long as their notifications are there. Only in memory.
    drafts: HashMap<u32, String>,
    told: Vec<Told>,
    out: Vec<Request>,
}

impl ControlCenter {
    pub fn new(g: Rc<Gfx>, worker: Worker, watch: Watch, listener: Listener, control: WinId, Shown { theme, notes, tiles }: Shown) -> Self {
        watch.resend();
        // Finding radios and the screen can wait until the dock and bar are up.
        timer(control, TIMER_WARM, 1500);
        Self { g, worker, watch, listener, control, theme, status: Status::default(), notes, icons: HashMap::new(), asked: vec![], month: 0, copied: false, before: View::Panel, panel: None, closing: None, held: None, wheel: 0., list: None, tiles, top: 0, pop: None, answer: None, drafts: HashMap::new(), told: vec![], out: vec![] }
    }
    pub fn requests(&mut self) -> Vec<Request> { std::mem::take(&mut self.out) }

    /// Call when a setting, the look or the monitors changed.
    pub fn update(&mut self, theme: Theme, tiles: Vec<Tile>, screens: &[Monitor]) -> Result<()> {
        let other = std::mem::replace(&mut self.tiles, tiles) != self.tiles;
        let there = self.panel.as_ref().is_none_or(|p| screens.iter().any(|m| m.same(&p.place.monitor)));
        if self.theme == theme && there { return if other { self.refresh() } else { Ok(()) } }
        (self.theme, self.closing, self.held) = (theme, None, None);
        let Some(old) = self.panel.take() else { return Ok(()) };
        if !there || old.place.view == View::Pop { self.quiet(); return Ok(()) }
        // The user may have changed the look from this very panel, so it stays open in the new one.
        let mut p = Panel::new(&self.g, &self.theme, old.place)?;
        p.enter(old.typing);
        self.fill(&mut p)?;
        p.light(&self.g, &self.theme, old.lit, old.keyboard)?;
        p.surface.show(true);
        p.surface.activate();
        self.panel = Some(p);
        Ok(())
    }

    /// The monitor a panel is open on.
    pub fn open_on(&self) -> Option<Rect> { self.panel.as_ref().filter(|p| p.place.view != View::Pop).map(|p| p.place.monitor.rect) }

    /// Opens a panel, or closes it if it is open.
    pub fn toggle(&mut self, mut place: Place) -> Result<()> {
        if let Some(p) = &self.panel {
            // The pages belong to the Control Center.
            let main = |v| if matches!(v, View::Tiles | View::Sound | View::Networks | View::Devices) { View::Panel } else { v };
            if main(p.place.view) == main(place.view) { return self.close(true) }
            // One panel takes the place of another, and goes back to the same app.
            if p.place.view != View::Pop || p.place.back != 0 { place.back = p.place.back }
            self.close(false)?;
        }
        self.watch.controls(true);
        self.watch.open(place.view.want());
        if place.view.notes() { self.listener.look() }
        (self.closing, self.month, self.before, self.top) = (None, 0, View::Panel, 0);
        let mut p = Panel::new(&self.g, &self.theme, place)?;
        self.fill(&mut p)?;
        if place.keyboard { let first = p.first(); p.light(&self.g, &self.theme, first, true)? }
        p.sheet.grow(&self.g, &self.theme, p.opener())?;
        p.surface.show(true);
        p.surface.activate();
        self.panel = Some(p);
        Ok(())
    }

    /// Shows a notification that has just come, and takes it away again after a while. Whatever the user has open is more important.
    pub fn pop(&mut self, place: Place, n: Note) -> Result<()> {
        if let Some(p) = &self.panel {
            if p.place.view != View::Pop || p.typing || p.lit.is_some() || self.answer.is_some() { return Ok(()) }
            self.pop = Some(n);
            timer(self.control, TIMER_POP, STAYS);
            return self.refresh();
        }
        (self.closing, self.pop) = (None, Some(n));
        // It takes the keyboard only for an answer.
        let mut p = Panel::new(&self.g, &self.theme, Place { view: View::Pop, back: 0, keyboard: false, ..place })?;
        self.fill(&mut p)?;
        p.sheet.grow(&self.g, &self.theme, p.opener())?;
        p.surface.show(true);
        self.panel = Some(p);
        timer(self.control, TIMER_POP, STAYS);
        Ok(())
    }

    /// Shows another page in the open panel.
    fn go(&mut self, view: View) -> Result<()> {
        let Some(mut p) = self.panel.take() else { return Ok(()) };
        let (from, keyboard) = (p.place.view, p.keyboard || p.typing);
        self.before = if view == View::Panel { View::Panel } else { from };
        (p.place.view, self.held, self.wheel, p.away) = (view, None, 0., false);
        self.watch.open(view.want());
        let air = match view { View::Networks => Some(Air::Wifi), View::Devices => Some(Air::Bluetooth), _ => None };
        self.list = air.map(|a| (List::new(a, room(&p.place)), Nearby::look(a)));
        p.enter(false);
        p.lit = None;
        self.fill(&mut p)?;
        // Coming back, the keyboard goes to what led there.
        let led = match from { View::Tiles => Part::Edit, View::Sound => Part::Sound, View::Networks => Part::Networks, View::Devices => Part::Devices, _ => Part::Track };
        let first = Some(led).filter(|l| p.items.iter().any(|i| i.part == *l && i.active())).or(p.first());
        p.light(&self.g, &self.theme, first.filter(|_| keyboard), keyboard)?;
        if self.theme.animate { p.sheet.on.SetOpacity(0.)?; fade(&self.g.comp, &p.sheet.on.cast()?, 1., self.theme.time.open)? }
        self.panel = Some(p);
        Ok(())
    }

    /// Call once a minute, for the times beside notifications.
    pub fn minute(&mut self) -> Result<()> { if self.panel.as_ref().is_some_and(|p| p.place.view.notes()) { self.refresh() } else { Ok(()) } }

    /// Nothing is shown any more, so nothing needs watching.
    fn quiet(&mut self) {
        self.watch.open(Want::Nothing);
        for t in [TIMER_SECOND, TIMER_POP] { cancel_timer(self.control, t) }
        self.put_aside();
        self.pop = None;
        (self.held, self.wheel, self.copied, self.list) = (None, 0., false, None);
        self.icons.clear();
        self.asked.clear();
    }

    fn close(&mut self, give_back: bool) -> Result<()> {
        let Some(p) = self.panel.take() else { return Ok(()) };
        self.quiet();
        if give_back && p.place.back != 0 && !apps::minimized(p.place.back) { apps::focus(p.place.back) }
        if self.theme.animate {
            p.sheet.shrink(&self.g, &self.theme, p.opener())?;
            self.closing = Some(p);
            timer(self.control, TIMER_GONE, self.theme.time.close + 10);
        }
        Ok(())
    }

    /// Puts what there is to say on a panel.
    fn fill(&mut self, p: &mut Panel) -> Result<()> {
        let (today, now) = (system::today(), system::now_ms());
        let month = today.month_away(self.month);
        let (week, names) = if p.place.view == View::Today { (system::week(), [system::written(today, "dddd d"), system::written(month, "MMMM yyyy")]) } else { Default::default() };
        let m = p.place.monitor;
        let f = Facts { view: p.place.view, status: &self.status, held: self.held, notes: &self.notes, pop: self.pop.as_ref(), answer: self.answer.as_ref(), tiles: &self.tiles, top: self.top, awake: system::stays_awake(), list: self.list.as_ref().map(|l| &l.0), typing: p.typing, today, month, week: &week, names: &names, now, dark: self.theme.dark, copied: self.copied, icons: &self.icons, room: room(&p.place) };
        let (items, w, h) = f.layout();
        p.fill(&self.g, &self.theme, items, w, h)?;
        if p.place.view == View::Sound {
            for a in &self.status.playing { if !self.asked.contains(&a.app.key) { self.asked.push(a.app.key.clone()); self.worker.send(Job::Icon(a.app.clone(), (ICON * m.scale).round() as u32)) } }
        }
        let runs = p.place.view == View::Music && self.status.media.as_ref().is_some_and(|m| m.playing && m.time.is_some());
        if runs { timer(self.control, TIMER_SECOND, 1000) } else { cancel_timer(self.control, TIMER_SECOND) }
        Ok(())
    }

    /// Shows the current state. Draws only what changed.
    fn refresh(&mut self) -> Result<()> {
        let Some(mut p) = self.panel.take() else { return Ok(()) };
        let done = self.fill(&mut p);
        self.panel = Some(p);
        done
    }

    /// The notification in this row, or the one that came by itself.
    fn note(&self, i: u8) -> Option<&Note> {
        if self.pop.is_some() { return self.pop.as_ref() }
        match &self.notes { Notes::On(all) => all.get(i as usize), _ => None }
    }
    fn named(&self, id: u32) -> Option<&Note> {
        let all = match &self.notes { Notes::On(all) => &all[..], _ => &[] };
        self.pop.iter().chain(all).find(|n| n.id == id)
    }
    /// Ends an answer, but keeps what was written.
    fn put_aside(&mut self) {
        if let Some(Answer { id, line: Some(l), .. }) = self.answer.take() && !self.told.iter().any(|t| t.id == id) {
            if l.is_empty() { self.drafts.remove(&id); } else { self.drafts.insert(id, l.text().into()); }
        }
    }
    /// The text that keys go to, unless it is on its way.
    fn line(&mut self) -> Option<&mut Line> {
        match &mut self.answer { Some(a) => a.line.as_mut().filter(|_| a.sent != Sent::Waiting), None => self.list.as_mut().map(|l| &mut l.0.line) }
    }
    /// Begins an answer.
    fn reply(&mut self, i: u8) -> Result<()> {
        let Some(id) = self.note(i).map(|n| n.id) else { return Ok(()) };
        self.put_aside();
        let mut line = Line::paragraph(self.drafts.get(&id).map_or("", |s| s));
        line.go(Go::End, false);
        self.answer = Some(Answer { id, line: Some(line), sent: Sent::Writing });
        cancel_timer(self.control, TIMER_POP);
        if let Some(p) = self.panel.as_mut().filter(|p| p.place.view == View::Pop && p.place.back == 0) {
            p.place.back = apps::front().map_or(0, |f| f.0);
            if !p.surface.activate() { p.surface.take_over(); }
        }
        self.follow(Step::Type)
    }
    /// Hands a press to the app of a notification. [`Event::Told`] says whether it took it.
    fn tell(&mut self, id: u32, button: Button, text: &str, or: Option<App>) {
        let Some(n) = self.named(id) else { return };
        self.listener.press(n, &button, n.offer.given(text));
        self.told.push(Told { id, text: text.into(), or });
    }
    /// The app took it, so its notification is done with. Otherwise nothing that was written gets lost.
    fn heard(&mut self, id: u32, ok: bool) -> Result<()> {
        let Some(i) = self.told.iter().position(|t| t.id == id) else { return Ok(()) };
        let t = self.told.remove(i);
        let open = self.answer.as_ref().is_some_and(|a| a.id == id);
        if ok {
            self.drafts.remove(&id);
            self.listener.remove(vec![id]);
            if open { self.answer = None }
            return if self.pop.as_ref().is_some_and(|n| n.id == id) { self.close(true) } else { self.refresh() };
        }
        if let Some(app) = t.or { self.worker.send(Job::Launch(app)); return Ok(()) }
        if !open { if !t.text.is_empty() { self.drafts.insert(id, t.text); } return Ok(()) }
        if let Some(a) = &mut self.answer { a.sent = Sent::Failed }
        if self.pop.is_some() { timer(self.control, TIMER_POP, STAYS) }
        self.refresh()
    }
    /// Shows other tiles.
    fn scroll(&mut self, to: usize) -> Result<()> {
        let most = tiles::most_top(self.tiles.iter().filter(|t| there(**t, &self.status)).count());
        let to = to.min(most);
        if std::mem::replace(&mut self.top, to) == to { Ok(()) } else { self.refresh() }
    }

    fn follow(&mut self, s: Step) -> Result<()> {
        match s {
            Step::Nothing => return Ok(()),
            Step::Look => {}
            Step::Type => self.enter(true)?,
            Step::Do(d) => if let Some((_, near)) = &self.list { near.tell(d) },
            Step::Windows => return self.open(if self.list.as_ref().is_some_and(|l| l.0.air == Air::Bluetooth) { "ms-settings:bluetooth" } else { "ms-availablenetworks:" }),
        }
        self.refresh()
    }
    /// Puts the keyboard into the text field, or takes it out.
    fn enter(&mut self, on: bool) -> Result<()> {
        let Some(p) = &mut self.panel else { return Ok(()) };
        p.enter(on);
        if on { p.light(&self.g, &self.theme, None, false) } else { Ok(()) }
    }
    /// Moves the keyboard to the next control, and a list along with it.
    fn walk(&mut self, by: isize) -> Result<()> {
        let Some(p) = &self.panel else { return Ok(()) };
        if let (Some(Part::Row(i)), true) = (p.lit, p.keyboard) {
            let rows: Vec<u8> = p.items.iter().filter_map(|i| if let Part::Row(n) = i.part { Some(n) } else { None }).collect();
            let under = p.items.iter().any(|i| i.part == Part::Act);
            if if by > 0 { rows.last() == Some(&i) && !under } else { rows.first() == Some(&i) } {
                // Some rows can only be read, so the next one may be further away.
                while let Some((l, _)) = &mut self.list && l.scroll(by.signum() as i32) {
                    let to = Part::Row(if by > 0 { l.visible().saturating_sub(1) as u8 } else { 0 });
                    self.refresh()?;
                    let Some(p) = &mut self.panel else { return Ok(()) };
                    if p.items.iter().any(|i| i.part == to) { return p.light(&self.g, &self.theme, Some(to), true) }
                }
            }
        }
        let Some(to) = self.panel.as_ref().and_then(|p| p.next(by)) else { return Ok(()) };
        self.enter(to == Part::Field)?;
        if to != Part::Field && let Some(p) = &mut self.panel { p.light(&self.g, &self.theme, Some(to), true)? }
        self.refresh()
    }
    /// A key while the text field has the keyboard.
    fn write(&mut self, key: Key, with: With) -> Result<()> {
        match key {
            Key::Tab => return self.walk(if with.shift { -1 } else { 1 }),
            Key::Up => return self.walk(-1),
            Key::Down => return self.walk(1),
            Key::Enter => return self.press(Part::Act),
            _ => {}
        }
        if matches!(key, Key::Copy | Key::Cut) && self.list.as_ref().is_some_and(|l| l.0.secret()) { return Ok(()) }
        let Some(line) = self.line() else { return Ok(()) };
        edit(line, key, with);
        self.refresh()
    }
    fn open(&mut self, page: &str) -> Result<()> {
        self.worker.send(Job::Open(page.into()));
        self.close(false)
    }

    fn level(&self, part: Part) -> Option<u8> { level(&self.status, self.held, part, system::now_ms()) }

    pub fn handle(&mut self, e: &Event) -> Result<()> {
        let win = match *e {
            Event::Status(ref s) => {
                let was = std::mem::replace(&mut self.status, s.clone());
                // What keeps the screen on would empty the battery.
                let charge = |s: &Status| s.battery.map(|b| (b.percent, b.plugged_in));
                if let (Some(a), Some(b)) = (charge(&was), charge(s)) && matches!(power(a, b), Some(News::Low(_))) { system::stay_awake(false) }
                // Looking around starts afresh when the radio goes on or off.
                if let (Some((list, near)), Some(p)) = (&mut self.list, &self.panel) && radio(&was, list.air) != radio(s, list.air) { (*list, *near) = (List::new(list.air, room(&p.place)), Nearby::look(list.air)) }
                let dragging = self.panel.as_ref().is_some_and(|p| p.drag.is_some());
                // Windows confirmed the value, so there is nothing left to bridge.
                if !dragging && self.held.is_some_and(|(part, v)| level(s, None, part, system::now_ms()) == Some(v)) { self.held = None }
                return self.refresh();
            }
            Event::Nearby(air, ref found) => {
                let Some((list, _)) = self.list.as_mut().filter(|l| l.0.air == air) else { return Ok(()) };
                let step = list.update(found.clone());
                if let Some(p) = self.panel.as_mut().filter(|p| p.away) { p.away = false; p.surface.activate(); }
                return self.follow(step);
            }
            Event::Notes(ref n) => {
                self.notes = n.clone();
                let there = |id: u32| matches!(n, Notes::On(all) if all.iter().any(|n| n.id == id));
                self.drafts.retain(|id, _| there(*id));
                // Its buttons may have been found only now.
                if let (Some(p), Notes::On(all)) = (&mut self.pop, n) && let Some(n) = all.iter().find(|n| n.id == p.id) { *p = n.clone() }
                // Answered or dismissed elsewhere, such as on a phone.
                if self.answer.as_ref().is_some_and(|a| a.sent != Sent::Waiting && !there(a.id)) { self.answer = None }
                return if self.pop.as_ref().is_some_and(|n| !there(n.id)) && self.told.is_empty() { self.close(true) } else { self.refresh() };
            }
            Event::Told(id, ok) => return self.heard(id, ok),
            Event::Timer(TIMER_POP) => {
                if self.panel.as_ref().is_none_or(|p| p.place.view != View::Pop || p.typing) { return Ok(()) }
                if self.told.is_empty() { return self.close(true) }
                timer(self.control, TIMER_POP, LINGERS);
                return Ok(());
            }
            Event::Icon { ref app, size, ref pixels, dressed: None } if self.asked.contains(&app.key) => {
                self.icons.insert(app.key.clone(), Arc::new(Cover { size: (size, size), pixels: pixels.clone() }));
                return self.refresh();
            }
            Event::ClockChanged | Event::Timer(TIMER_SECOND) => return self.refresh(),
            Event::Timer(TIMER_COPIED) => { self.copied = false; return self.refresh() }
            Event::Timer(TIMER_WARM) => { self.watch.controls(true); return Ok(()) }
            Event::Timer(TIMER_GONE) => { self.closing = None; return Ok(()) }
            Event::Timer(TIMER_SETTLE) => {
                if self.panel.as_ref().is_some_and(|p| p.drag.is_some()) { return Ok(()) }
                self.held = None;
                return self.refresh();
            }
            Event::Move { win, .. } | Event::Leave { win } | Event::Down { win, .. } | Event::Up { win, .. } | Event::Key { win, .. } | Event::Typed { win, .. } | Event::Wheel { win, .. } | Event::Deactivated { win } | Event::Access { win, .. } | Event::Set { win, .. } => win,
            _ => return Ok(()),
        };
        let (g, t) = (self.g.clone(), self.theme.clone());
        let Some(p) = self.panel.as_mut().filter(|p| p.surface.id() == win) else { return Ok(()) };
        match e {
            Event::Move { x, y, .. } => match p.drag {
                Some(part) => { let v = p.value(part, *x); self.choose(part, v)? }
                // The panel may open under a resting pointer. Only real movement takes over from the keyboard.
                None => if p.pointer.moved(*x, *y) {
                    if p.place.view == View::Pop { cancel_timer(self.control, TIMER_POP) }
                    let at = p.at(*x, *y);
                    p.light(&g, &t, at, false)?
                },
            },
            Event::Leave { .. } => {
                if p.place.view == View::Pop && !p.typing { timer(self.control, TIMER_POP, LINGERS) }
                if p.drag.is_none() { p.push(&g, &t, None)?; p.light(&g, &t, None, false)? }
            }
            Event::Down { x, y, .. } => {
                let at = p.at(*x, *y);
                p.light(&g, &t, at, false)?;
                match at {
                    Some(Part::Field) => {
                        let (s, left) = (p.place.monitor.scale, p.items.iter().find(|i| i.part == Part::Field).map_or([0.; 4], |i| i.area));
                        let along = p.inside(*x, 0).0 - left[0] - draw::INSET;
                        let hit = |l: &Line| g.text_hit(l.text(), Font::Text, t.size.body * s, along * s + draw::shift(&g, &t, l, left[2], s));
                        if let Some((list, _)) = &mut self.list { let at = hit(&list.shown()); list.click_text(at) } else if let Some(l) = self.line() { let at = hit(l); l.go_to(at, false) }
                        self.follow(Step::Type)?
                    }
                    Some(part) if part.slides() => { p.drag = Some(part); let v = p.value(part, *x); self.choose(part, v)? }
                    _ => p.push(&g, &t, at)?,
                }
            }
            Event::Up { x, y, .. } => {
                if let Some(part) = p.drag.take() {
                    // A track jumps once, to where the pointer lets go.
                    if let (Part::Seek, Some((_, v))) = (part, self.held) { self.seek(v) }
                    timer(self.control, TIMER_SETTLE, 700);
                    return Ok(());
                }
                let (at, was) = (p.at(*x, *y), p.pressed);
                p.push(&g, &t, None)?;
                if let Some(part) = at.filter(|_| at == was) { self.press(part)? }
            }
            Event::Wheel { by, .. } if self.list.is_some() => {
                self.wheel -= by;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                if self.list.as_mut().is_some_and(|l| l.0.scroll(whole as i32)) { self.refresh()? }
            }
            Event::Typed { text, .. } if p.typing => if let Some(l) = self.line() { l.insert(text); self.refresh()? },
            Event::Wheel { by, .. } if p.place.view == View::Panel && !p.lit.is_some_and(|l| l.slides()) => {
                self.wheel -= by;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                self.scroll(self.top.saturating_add_signed(whole as isize))?
            }
            Event::Wheel { by, .. } => if let Some(part) = p.lit {
                self.wheel += by * STEP as f32;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                self.nudge(part, whole as i32)?
            },
            // Windows may be asking whether we may look for networks. The list appears once it has an answer.
            Event::Deactivated { .. } if self.list.as_ref().is_some_and(|l| l.0.waits()) => p.away = true,
            Event::Deactivated { .. } => self.close(false)?,
            Event::Access { id, focus, .. } => if let Some(part) = p.items.iter().find(|i| i.part.id() == *id && i.active()).map(|i| i.part) {
                if part == Part::Field { self.follow(Step::Type)? } else if *focus { p.light(&g, &t, Some(part), true)? } else { self.press(part)? }
            },
            Event::Set { id, value, .. } => if let Some(part) = p.items.iter().find(|i| i.part.id() == *id && i.active()).map(|i| i.part) {
                match value {
                    Value::Text(s) if part == Part::Field => if let Some(l) = self.line() { l.select_all(); l.insert(s); self.refresh()? },
                    Value::Step(n) => self.nudge(part, n * STEP)?,
                    Value::Number(v) => self.choose(part, v.round().clamp(0., 100.) as u8)?,
                    Value::Text(s) => if let Ok(v) = s.trim().trim_end_matches('%').trim().parse::<f64>() { self.choose(part, v.round().clamp(0., 100.) as u8)? },
                }
            },
            // Closes what was opened last: a row, then the page, then the panel.
            Event::Key { key: Key::Escape, .. } => {
                if self.pop.is_none() && self.answer.as_ref().is_some_and(|a| a.line.is_some()) { self.put_aside(); self.refresh()? } else if self.list.as_mut().is_some_and(|l| l.0.shut()) { self.refresh()? } else if p.items.iter().any(|i| i.part == Part::Back) { self.press(Part::Back)? } else { self.close(true)? }
            }
            Event::Key { key, with, .. } if p.typing => self.write(*key, *with)?,
            Event::Key { key, with, .. } => {
                let slider = p.lit.filter(|l| l.slides());
                match (key, slider) {
                    (Key::Back, _) => if p.items.iter().any(|i| i.part == Part::Back) { self.press(Part::Back)? },
                    (Key::Left, Some(s)) => self.nudge(s, -STEP)?,
                    (Key::Right, Some(s)) => self.nudge(s, STEP)?,
                    (Key::Home, Some(s)) => self.choose(s, 0)?,
                    (Key::End, Some(s)) => self.choose(s, 100)?,
                    (Key::Tab, _) => self.walk(if with.shift { -1 } else { 1 })?,
                    (Key::Down | Key::Right, _) => self.walk(1)?,
                    (Key::Up | Key::Left, _) => self.walk(-1)?,
                    (Key::Enter, None) => if let Some(part) = p.lit { self.press(part)? },
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn nudge(&mut self, part: Part, by: i32) -> Result<()> {
        if by == 0 { return Ok(()) }
        match self.level(part) { Some(v) => self.choose(part, step(v, by)), None => Ok(()) }
    }

    /// Sets a slider. The panel shows the choice until Windows confirms it, or for 0.7 seconds after the last change.
    fn choose(&mut self, part: Part, v: u8) -> Result<()> {
        if self.level(part).is_none_or(|now| now == v) { return Ok(()) }
        match part {
            Part::Volume => self.watch.set_volume(v),
            Part::Brightness => self.watch.set_brightness(v),
            Part::App(i) => if let Some(a) = self.status.playing.get(i as usize) { self.watch.set_app_volume(&a.app.key, v) },
            _ => if self.panel.as_ref().is_none_or(|p| p.drag.is_none()) { self.seek(v) },
        }
        self.held = Some((part, v));
        timer(self.control, TIMER_SETTLE, 700);
        self.refresh()
    }
    fn seek(&self, percent: u8) { if let Some(t) = self.status.media.as_ref().and_then(|m| m.time) { self.watch.seek(t.length * percent as i64 / 100) } }

    fn press(&mut self, part: Part) -> Result<()> {
        let radio = |kind, r: Option<platform::radio::Radio>| if let Some(r) = r.filter(|r| !r.changing && !r.locked) { self.watch.set_radio(kind, !r.on) };
        let view = self.panel.as_ref().map_or(View::Panel, |p| p.place.view);
        let page = match part {
            Part::Wifi => { radio(Air::Wifi, self.status.wifi); return Ok(()) }
            Part::Bluetooth => { radio(Air::Bluetooth, self.status.bluetooth); return Ok(()) }
            Part::Mute => { self.watch.toggle_mute(); return Ok(()) }
            Part::Play => { self.watch.toggle_play(); return Ok(()) }
            Part::Previous | Part::Next => { self.watch.skip(part == Part::Next); return Ok(()) }
            Part::Shuffle => { if let Some(on) = self.status.media.as_ref().and_then(|m| m.shuffle) { self.watch.shuffle(!on) } return Ok(()) }
            Part::Repeat => {
                if let Some(r) = self.status.media.as_ref().and_then(|m| m.repeat) { self.watch.repeat(player::after(r)) }
                return Ok(());
            }
            Part::Dark => { self.out.push(Request::Dark(!self.theme.dark)); return Ok(()) }
            Part::Awake => { system::stay_awake(!system::stays_awake()); return self.refresh() }
            Part::Microphone => { self.watch.toggle_mic(); return Ok(()) }
            Part::Lock => { self.close(false)?; return system::power(system::Power::Lock) }
            Part::More => { let to = self.top + tiles::ROWS; let end = tiles::most_top(self.tiles.iter().filter(|t| there(**t, &self.status)).count()); return self.scroll(if self.top < end { to } else { 0 }) }
            Part::Edit => return self.go(View::Tiles),
            Part::Pick(i) => { if let Some(t) = Tile::ALL.get(i as usize) { self.out.push(Request::Tiles(tiles::toggled(&self.tiles, *t))) } return Ok(()) }
            Part::Usual => { self.out.push(Request::Tiles(Tile::usual())); return Ok(()) }
            Part::Reply(i) => return self.reply(i),
            Part::Act if self.answer.is_some() => {
                let Some((id, text)) = self.answer.as_ref().and_then(|a| Some((a.id, a.line.as_ref()?.text().trim().to_string()))).filter(|a| !a.1.is_empty()) else { return Ok(()) };
                if self.answer.as_ref().is_some_and(|a| a.sent == Sent::Waiting) { return Ok(()) }
                let Some(send) = self.named(id).and_then(|n| n.offer.reply.as_ref()).map(|r| r.send.clone()) else { return Ok(()) };
                self.tell(id, send, &text, None);
                if let Some(a) = &mut self.answer { a.sent = Sent::Waiting }
                return self.refresh();
            }
            Part::Does(i, k) => {
                let Some((id, b)) = self.note(i).and_then(|n| Some((n.id, n.offer.buttons.get(k as usize)?.clone()))) else { return Ok(()) };
                self.put_aside();
                self.tell(id, b, "", None);
                self.answer = Some(Answer { id, line: None, sent: Sent::Waiting });
                return self.refresh();
            }
            Part::Desktop => { self.worker.send(Job::Desktop); return self.close(false) }
            Part::Sound => return self.go(View::Sound),
            Part::Networks => return self.go(View::Networks),
            Part::Devices => return self.go(View::Devices),
            Part::Row(_) | Part::Act | Part::No | Part::Reveal => {
                let Some((list, _)) = &mut self.list else { return Ok(()) };
                let step = list.press(part);
                return self.follow(step);
            }
            Part::Field => return self.follow(Step::Type),
            Part::Device(_) if view == View::Panel => return self.go(View::Devices),
            Part::Track => return self.go(View::Music),
            Part::Back => { let to = if self.before == view { View::Panel } else { self.before }; return self.go(to) }
            Part::Earlier | Part::Later => { self.month = (self.month + if part == Part::Later { 1 } else { -1 }).clamp(-1200, 1200); return self.refresh() }
            Part::Allow if self.notes == Notes::Off => { self.out.push(Request::Notes); return Ok(()) }
            Part::Clear => { if let Notes::On(all) = &self.notes { self.listener.remove(all.iter().map(|n| n.id).collect()) } return Ok(()) }
            Part::Note(i) | Part::Dismiss(i) => {
                let Some(n) = self.note(i).cloned() else { return Ok(()) };
                if part == Part::Dismiss(i) { self.listener.remove(vec![n.id]); return if self.pop.is_some() { self.close(true) } else { Ok(()) } }
                // Its app may go to what it is about, such as that conversation. Otherwise it just opens.
                match &n.offer.open { Some(b) => self.tell(n.id, b.clone(), "", Some(n.app.clone())), None => self.worker.send(Job::Launch(n.app.clone())) }
                return self.close(false);
            }
            Part::Copy => {
                self.copied = match &self.pop { Some(n) => n.code.as_deref(), None => content::fresh_code(&self.notes, system::now_ms()) }.is_some_and(clipboard::copy_secret);
                timer(self.control, TIMER_COPIED, 2000);
                return self.refresh();
            }
            Part::None | Part::Said(_) | Part::Volume | Part::Brightness | Part::Seek | Part::App(_) => return Ok(()),
            // Windows has no supported way to change these, so open its own page.
            Part::Network => "ms-settings:network-status",
            Part::Device(_) => "ms-settings:bluetooth",
            Part::Quiet => "ms-settings:quiethours",
            Part::NightLight => "ms-settings:nightlight",
            Part::Hotspot => "ms-settings:network-mobilehotspot",
            Part::Airplane => "ms-settings:network-airplanemode",
            Part::Saver => "ms-settings:batterysaver",
            Part::Cast => "ms-settings-connectabledevices:devicediscovery",
            Part::Project => "DisplaySwitch.exe",
            Part::Screenshot => "ms-screenclip:",
            Part::Display => "ms-settings:display",
            Part::Output(_) => "ms-settings:sound",
            Part::Page => match view { View::Networks => "ms-settings:network-wifi", View::Devices => "ms-settings:bluetooth", _ => "ms-settings:sound" },
            Part::Location => "ms-settings:privacy-location",
            Part::Battery => "ms-settings:powersleep",
            Part::Settings => "ms-settings:",
            Part::Allow => "ms-settings:privacy-notifications",
            Part::Center => "ms-actioncenter:",
        };
        self.open(page)
    }
}
/// Whether a radio is on, or None without one.
fn radio(s: &Status, air: Air) -> Option<bool> { match air { Air::Wifi => s.wifi, Air::Bluetooth => s.bluetooth }.map(|r| r.on) }
/// The most height for a panel.
fn room(p: &Place) -> f32 { p.monitor.free.height() as f32 / p.monitor.scale - p.top - 2. * MARGIN }
impl Drop for ControlCenter { fn drop(&mut self) { self.watch.open(Want::Nothing); self.watch.controls(false) } }

impl Panel {
    fn new(g: &Gfx, t: &Theme, place: Place) -> Result<Self> {
        let s = place.monitor.scale;
        let surface = Surface::new(if place.view == View::Pop { Kind::Panel } else { Kind::Popup }, match place.view { View::Music | View::Today | View::Notes | View::Pop => place.view.name(), _ => "Control Center" })?;
        let access = Access::new(&surface);
        let scene = g.scene(&surface)?;
        let radius = t.radius.panel * s;
        let sheet = Sheet::new(g, Glass::new(g, t, radius, s)?, radius)?;
        scene.root.Children()?.InsertAtTop(&sheet.glass.root)?;
        let glow = g.comp.CreateSpriteVisual()?;
        glow.SetIsVisible(false)?;
        Ok(Self { surface, _scene: scene, access, sheet, place, wide: 0., left: 0, items: vec![], pictures: vec![], glow, lit: None, keyboard: false, pressed: None, drag: None, pointer: Pointer::default(), typing: false, away: false })
    }

    fn enter(&mut self, on: bool) { self.typing = on; self.surface.keys(if on { Keys::Typing } else { Keys::Moving }) }

    /// Shows these items, reusing what is already there.
    fn fill(&mut self, g: &Gfx, t: &Theme, items: Vec<Item>, wide: f32, height: f32) -> Result<()> {
        if items == self.items { return Ok(()) }
        if self.typing && !items.iter().any(|i| i.part == Part::Field) {
            self.enter(false);
            // The row that the field belonged to gets the keyboard.
            let at = self.items.iter().position(|i| i.part == Part::Field).unwrap_or(0);
            (self.lit, self.keyboard) = (self.items[..at].iter().rfind(|i| matches!(i.part, Part::Row(_) | Part::Note(_))).map(|i| i.part), true);
        }
        // Rows go by number. If another one took the place of the row being pressed or dragged, let go of it.
        let name = |all: &[Item], p| all.iter().find(|i| i.part == p).map(|i| i.label.clone());
        let moved = |p: Option<Part>| p.is_some_and(|p| matches!(p, Part::App(_) | Part::Output(_) | Part::Device(_) | Part::Note(_) | Part::Dismiss(_) | Part::Reply(_) | Part::Does(..) | Part::Row(_)) && name(&items, p) != name(&self.items, p));
        let (press, drag) = (moved(self.pressed), moved(self.drag));
        if press { self.pressed = None }
        if drag { self.drag = None }
        let s = self.place.monitor.scale;
        let same = wide == self.wide && items.len() == self.items.len() && items.iter().zip(&self.items).all(|(a, b)| a.same_place(b));
        if same {
            for ((new, old), v) in items.iter().zip(&self.items).zip(&self.pictures) { if !new.same_look(old) { v.SetBrush(&draw::item(g, t, new, s)?)? } }
            self.items = items;
        } else {
            // Something appeared or went away, such as a track, so everything may have moved.
            let r = self.place.monitor.free;
            let (w, h) = ((wide * s).round(), (height * s).round());
            let [left, top, right, bottom] = ROOM.map(|e| (e * s).round());
            let edge = (MARGIN * s).round() as i32;
            // Below what opened it, but always on the screen.
            let last = r.right - edge - w as i32;
            let x = self.place.from.map_or(last, |f| (f - w as i32 / 2).min(last).max(r.left + edge));
            (self.wide, self.left) = (wide, x);
            let (x, y) = (x, r.top + (self.place.top * s).round() as i32);
            self.surface.place(Rect::new(x - left as i32, y - top as i32, x + w as i32 + right as i32, y + h as i32 + bottom as i32));
            self.sheet.travel(g, [left, top, w, h], t.springs.panel, t.animate)?;
            let all = self.sheet.on.Children()?;
            for p in self.pictures.drain(..) { all.Remove(&p)? }
            if self.glow.Parent().is_ok() { all.Remove(&self.glow)? }
            for i in &items {
                let v = g.comp.CreateSpriteVisual()?;
                let [l, top, w, h] = i.area.map(|n| (n * s).round());
                v.SetOffset(v3(l, top))?;
                v.SetSize(v2(w, h))?;
                v.SetBrush(&draw::item(g, t, i, s)?)?;
                all.InsertAtTop(&v)?;
                self.pictures.push(v);
            }
            all.InsertAtTop(&self.glow)?;
            let active = |items: &[Item]| -> Vec<Part> { items.iter().filter(|i| i.active()).map(|i| i.part).collect() };
            let (old, new) = (active(&self.items), active(&items));
            self.items = items;
            let (lit, keyboard) = (self.lit.take(), self.keyboard);
            self.glow.SetIsVisible(false)?;
            // If what had the keyboard is gone, whatever is in its place gets it.
            let near = || old.iter().position(|p| Some(*p) == lit).filter(|_| keyboard).and_then(|i| new.get(i).or(new.last())).copied();
            self.light(g, t, lit.filter(|l| new.contains(l)).or_else(near), keyboard)?;
        }
        self.tell();
        Ok(())
    }

    /// The point on its top edge below whatever opened it, in window pixels.
    fn opener(&self) -> (f32, f32) {
        let s = self.place.monitor.scale;
        (self.place.from.map_or(ROOM[0] + self.wide, |x| (x - self.left) as f32 / s + ROOM[0]) * s, ROOM[1] * s)
    }
    fn first(&self) -> Option<Part> { self.items.iter().find(|i| i.active() && !matches!(i.part, Part::Settings | Part::Edit | Part::Battery | Part::Clear)).map(|i| i.part) }
    /// Pointer position inside the panel, at 100% scaling.
    fn inside(&self, x: i32, y: i32) -> (f32, f32) { let s = self.place.monitor.scale; (x as f32 / s - ROOM[0], y as f32 / s - ROOM[1]) }
    fn at(&self, x: i32, y: i32) -> Option<Part> { let (x, y) = self.inside(x, y); self.items.iter().find(|i| i.active() && i.contains(x, y)).map(|i| i.part) }
    fn value(&self, part: Part, x: i32) -> u8 {
        let (l, w) = self.items.iter().find(|i| i.part == part).map_or((0., 0.), |i| i.track());
        value_at(self.inside(x, 0).0, l, w)
    }

    /// The control after or before the one that has the keyboard.
    fn next(&self, by: isize) -> Option<Part> {
        let all: Vec<Part> = self.items.iter().filter(|i| i.active()).map(|i| i.part).collect();
        let n = all.len() as isize;
        let at = self.lit.or(self.typing.then_some(Part::Field)).and_then(|l| all.iter().position(|p| *p == l)).map_or(if by > 0 { -1 } else { n }, |i| i as isize);
        (n > 0).then(|| all[(at + by).rem_euclid(n) as usize])
    }

    /// Shows which button is held down.
    fn push(&mut self, g: &Gfx, t: &Theme, on: Option<Part>) -> Result<()> {
        if std::mem::replace(&mut self.pressed, on) == on { return Ok(()) }
        self.shine(g, t)
    }

    fn light(&mut self, g: &Gfx, t: &Theme, to: Option<Part>, keyboard: bool) -> Result<()> {
        if to == self.lit && keyboard == self.keyboard { return Ok(()) }
        let told = self.keyboard || keyboard;
        (self.lit, self.keyboard) = (to, keyboard);
        self.shine(g, t)?;
        if told { self.tell() }
        Ok(())
    }

    fn shine(&self, g: &Gfx, t: &Theme) -> Result<()> {
        let (to, keyboard) = (self.lit, self.keyboard);
        let item = to.and_then(|p| self.items.iter().find(|i| i.part == p));
        // A slider under the pointer needs no highlight; its handle is enough.
        let item = item.filter(|i| keyboard || !i.part.slides() && i.part != Part::Field);
        self.glow.SetIsVisible(item.is_some())?;
        if let Some(i) = item {
            let s = self.place.monitor.scale;
            // On the play button, which has the colour of the ring, it couldn't be seen.
            let out = if keyboard && matches!(i.look, Look::Round(_) | Look::Player(player::Look::Main(_))) { paint::AROUND } else { 0. };
            let [x, y, w, h] = i.area;
            let [l, top, w, h] = [x - out, y - out, w + 2. * out, h + 2. * out].map(|n| (n * s).round());
            let r = match i.look {
                Look::Player(player::Look::Progress { .. }) => t.radius.card * s,
                Look::Round(_) | Look::Player(_) | Look::Icon(_) | Look::Link { .. } | Look::Button(..) | Look::Press(_) => w.min(h) / 2.,
                _ => t.radius.card * s,
            };
            let own = player::toned(t, i.tone);
            let t = own.as_ref().unwrap_or(t);
            self.glow.SetOffset(v3(l, top))?;
            self.glow.SetSize(v2(w, h))?;
            self.glow.SetBrush(&g.draw(w, h, |c| {
                if keyboard { paint::ring(c, t, [0., 0., w, h], r, s) } else { paint::lit(c, t, [0., 0., w, h], r, self.pressed == to, s) }
            })?)?;
        }
        Ok(())
    }

    fn tell(&mut self) {
        let s = self.place.monitor.scale;
        let c: Vec<_> = self.items.iter().filter(|i| i.part != Part::None).map(|i| {
            let [l, t, w, h] = i.area;
            let (l, t) = (l + ROOM[0], t + ROOM[1]);
            Control::new(i.part.id(), i.label.clone(), i.role(), Rect::new((l * s) as i32, (t * s) as i32, ((l + w) * s) as i32, ((t + h) * s) as i32)).state(i.state.clone()).help(i.help).disabled(i.disabled)
        }).collect();
        self.access.set(self.place.view.name(), Role::Dialog, &c, if self.typing { Part::Field.id() } else { self.lit.filter(|_| self.keyboard).map_or(0, |p| p.id()) });
    }
}

#[cfg(test)]
mod keyboard {
    use super::*;
    use content::tests::show;
    use platform::radio::Radio;
    use platform::status::Media;

    /// Uses a panel that is never shown.
    #[test]
    fn the_keyboard_keeps_its_place_when_items_come_and_go() {
        let Some(_session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let g = Gfx::new().unwrap();
        let t = Theme::new(&platform::theme::read(), &Default::default());
        let monitor = platform::shell::monitors()[0];
        let mut p = Panel::new(&g, &t, Place { view: View::Panel, monitor, top: 8., keyboard: true, back: 0, from: None }).unwrap();
        let fill = |p: &mut Panel, s: &Status| show(View::Panel, s, &Notes::Off, None, |f| { let (items, w, h) = f.layout(); p.fill(&g, &t, items, w, h).unwrap() });
        // Opened before Windows has told us about the Wi-Fi switch.
        let early = Status::default();
        let radio = Status { wifi: Some(Radio { on: true, ..Default::default() }), ..Default::default() };
        fill(&mut p, &early);
        assert_eq!(p.first(), Some(Part::Network));
        p.light(&g, &t, Some(Part::Network), true).unwrap();
        fill(&mut p, &radio);
        assert_eq!((p.lit, p.keyboard), (Some(Part::Wifi), true));
        // The track ends while its button has the keyboard.
        fill(&mut p, &Status { media: Some(Media { title: "A song".into(), playing: true, previous: true, next: true, ..Default::default() }), ..radio.clone() });
        p.light(&g, &t, Some(Part::Play), true).unwrap();
        fill(&mut p, &radio);
        assert!(p.lit.is_some() && p.keyboard);
        // The pointer has no place to keep.
        p.light(&g, &t, Some(Part::Wifi), false).unwrap();
        fill(&mut p, &early);
        assert_eq!(p.lit, None);
    }

    /// When a row closes, its text field goes away.
    #[test]
    fn a_closed_row_takes_the_keyboard_back_from_its_field() {
        let Some(_session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let g = Gfx::new().unwrap();
        let t = Theme::new(&platform::theme::read(), &Default::default());
        let mut p = Panel::new(&g, &t, Place { view: View::Networks, monitor: platform::shell::monitors()[0], top: 8., keyboard: true, back: 0, from: None }).unwrap();
        let mut l = content::tests::around(View::Networks).unwrap();
        let fill = |p: &mut Panel, l: &List| show(View::Networks, &content::tests::laptop(), &Notes::Off, None, |f| { let (items, w, h) = Facts { list: Some(l), typing: p.typing, ..*f }.layout(); p.fill(&g, &t, items, w, h).unwrap() });
        assert!(matches!(l.press(Part::Row(3)), Step::Type));
        p.enter(true);
        fill(&mut p, &l);
        assert!(p.typing);
        assert_eq!((p.next(1), p.next(-1)), (Some(Part::Reveal), Some(Part::Row(3))));
        assert!(l.shut());
        fill(&mut p, &l);
        assert_eq!((p.typing, p.lit, p.keyboard), (false, Some(Part::Row(3)), true));
    }

    /// A press must not reach a notification that came in under the pointer.
    #[test]
    fn a_new_notification_ends_the_press_on_the_old_one() {
        let Some(_session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let g = Gfx::new().unwrap();
        let t = Theme::new(&platform::theme::read(), &Default::default());
        let mut p = Panel::new(&g, &t, Place { view: View::Today, monitor: platform::shell::monitors()[0], top: 8., keyboard: false, back: 0, from: None }).unwrap();
        let fill = |p: &mut Panel, n: &Notes| show(View::Today, &Status::default(), n, None, |f| { let (items, w, h) = f.layout(); p.fill(&g, &t, items, w, h).unwrap() });
        let old = content::tests::notes(3);
        fill(&mut p, &old);
        p.pressed = Some(Part::Dismiss(0));
        let Notes::On(mut all) = old else { unreachable!() };
        all[2].text.push('!');
        fill(&mut p, &Notes::On(all.clone()));
        assert_eq!(p.pressed, Some(Part::Dismiss(0)));
        let first = platform::notes::Note { title: "Newer".into(), ..all[0].clone() };
        all.insert(0, first);
        fill(&mut p, &Notes::On(all));
        assert_eq!(p.pressed, None);
    }
}

/// The whole way of an answer and of the tiles, with panels that are never shown.
#[cfg(test)]
mod whole {
    use super::*;
    use content::tests::{laptop, notes};

    fn center(session: &platform::window::Session) -> ControlCenter {
        let g = Rc::new(Gfx::new().unwrap());
        let mut c = ControlCenter::new(g, Worker::start(&std::env::temp_dir()), Watch::start(), Listener::start(), session.id(), Shown { theme: Theme::new(&platform::theme::read(), &Default::default()), notes: notes(3), tiles: Tile::usual() });
        c.status = laptop();
        c
    }
    /// `back` keeps it from taking the keyboard from whoever uses the PC.
    fn open(c: &mut ControlCenter, view: View) -> WinId {
        let place = Place { view, monitor: platform::shell::monitors()[0], top: 8., keyboard: false, back: 1, from: None };
        if view == View::Pop && let Notes::On(all) = &c.notes { c.pop = Some(all[0].clone()) }
        c.panel = Some(Panel::new(&c.g, &c.theme, place).unwrap());
        c.refresh().unwrap();
        c.panel.as_ref().unwrap().surface.id()
    }
    fn written(c: &ControlCenter) -> Option<(String, Sent)> { c.answer.as_ref().and_then(|a| Some((a.line.as_ref()?.text().to_string(), a.sent))) }

    #[test]
    fn an_answer_goes_its_way_and_is_never_lost() {
        let Some(session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let mut c = center(&session);
        let write = |c: &mut ControlCenter, win, s: &str| c.handle(&Event::Typed { win, text: s.into() }).unwrap();
        for view in [View::Pop, View::Notes, View::Today] {
            let win = open(&mut c, view);
            assert!(!c.panel.as_ref().unwrap().typing, "{view:?} took the keyboard");
            c.press(Part::Reply(0)).unwrap();
            assert!(c.panel.as_ref().unwrap().typing);
            // Nothing to send yet.
            c.press(Part::Act).unwrap();
            assert_eq!(written(&c), Some((String::new(), Sent::Writing)));
            write(&mut c, win, "On my way");
            c.press(Part::Act).unwrap();
            write(&mut c, win, " again");
            c.press(Part::Act).unwrap();
            assert_eq!((written(&c), c.told.len()), (Some(("On my way".into(), Sent::Waiting)), 1));
            c.handle(&Event::Told(0, false)).unwrap();
            assert_eq!(written(&c), Some(("On my way".into(), Sent::Failed)));
            write(&mut c, win, "!");
            c.press(Part::Act).unwrap();
            // The panel may be closed before the app has answered.
            if view == View::Notes { c.close(false).unwrap(); c.handle(&Event::Told(0, false)).unwrap(); assert_eq!(c.drafts.remove(&0).as_deref(), Some("On my way!")); continue }
            c.handle(&Event::Told(0, true)).unwrap();
            assert!(c.answer.is_none() && c.told.is_empty() && c.drafts.is_empty() && c.panel.is_some() == (view == View::Today));
            c.close(false).unwrap();
        }
        // One that was begun is there again the next time, until its notification is gone.
        let win = open(&mut c, View::Notes);
        c.press(Part::Reply(0)).unwrap();
        write(&mut c, win, "Later");
        c.handle(&Event::Key { win, key: Key::Escape, with: With::default() }).unwrap();
        assert!(c.answer.is_none() && c.panel.as_ref().is_some_and(|p| !p.typing));
        c.press(Part::Reply(0)).unwrap();
        assert_eq!(written(&c), Some(("Later".into(), Sent::Writing)));
        c.handle(&Event::Notes(notes(0))).unwrap();
        assert!(c.answer.is_none() && c.drafts.is_empty() && !c.panel.as_ref().unwrap().typing);
        c.closing = None;
    }

    #[test]
    fn a_pop_up_gives_way_and_goes_by_itself() {
        let Some(session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let mut c = center(&session);
        let Notes::On(all) = notes(3) else { unreachable!() };
        let place = Place { view: View::Pop, monitor: platform::shell::monitors()[0], top: 8., keyboard: false, back: 0, from: None };
        // Not over something that the user has opened.
        open(&mut c, View::Panel);
        c.pop(place, all[1].clone()).unwrap();
        assert!(c.pop.is_none() && c.panel.as_ref().unwrap().place.view == View::Panel);
        c.close(false).unwrap();
        let shown = |c: &ControlCenter| c.pop.as_ref().map(|n| n.id);
        open(&mut c, View::Pop);
        assert!(c.open_on().is_none());
        // The next one takes its place, but not while the user is writing.
        c.pop(place, all[1].clone()).unwrap();
        assert_eq!(shown(&c), Some(1));
        c.pop(place, all[0].clone()).unwrap();
        c.press(Part::Reply(0)).unwrap();
        c.pop(place, all[2].clone()).unwrap();
        c.handle(&Event::Timer(TIMER_POP)).unwrap();
        assert_eq!(shown(&c), Some(0));
        c.close(false).unwrap();
        open(&mut c, View::Pop);
        c.handle(&Event::Timer(TIMER_POP)).unwrap();
        assert!(c.panel.is_none() && c.pop.is_none());
        // Read on a phone, so it isn't new any more.
        open(&mut c, View::Pop);
        c.handle(&Event::Notes(notes(0))).unwrap();
        assert!(c.panel.is_none());
        c.closing = None;
    }

    #[test]
    fn tiles_scroll_and_can_be_chosen() {
        let Some(session) = platform::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let mut c = center(&session);
        let win = open(&mut c, View::Panel);
        let first = |c: &ControlCenter| c.panel.as_ref().unwrap().items.iter().find(|i| matches!(i.look, Look::Tile { .. })).map(|i| i.part);
        for (by, to) in [(-1., Part::Dark), (-9., Part::Screenshot), (-1., Part::Screenshot), (9., Part::Wifi)] { c.handle(&Event::Wheel { win, by }).unwrap(); assert_eq!(first(&c), Some(to)) }
        for to in [Part::Awake, Part::Screenshot, Part::Wifi] { c.press(Part::More).unwrap(); assert_eq!(first(&c), Some(to)) }
        c.press(Part::Edit).unwrap();
        c.press(Part::Pick(0)).unwrap();
        c.press(Part::Usual).unwrap();
        let asked: Vec<Vec<Tile>> = c.requests().into_iter().map(|r| if let Request::Tiles(t) = r { t } else { panic!() }).collect();
        assert_eq!(asked, [Tile::usual()[1..].to_vec(), Tile::usual()]);
        let (t, screens) = (c.theme.clone(), platform::shell::monitors());
        c.update(t, asked[0].clone(), &screens).unwrap();
        c.press(Part::Back).unwrap();
        assert_eq!(first(&c), Some(Part::Bluetooth));
        c.closing = None;
    }
}

#[cfg(test)]
mod leaks {
    use super::*;
    use content::tests::{VIEWS, laptop, notes, show};
    use platform::window::start;

    /// Lets Windows finish what was started.
    fn settle(control: WinId, ms: u32) { timer(control, 99, ms); platform::run(|e| !matches!(e, Event::Timer(99))) }
    /// Private memory of this process, in KB.
    fn memory() -> i64 {
        let ask = format!("(Get-Process -Id {}).PrivateMemorySize64 / 1KB", std::process::id());
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().unwrap() as i64
    }

    /// Makes panels without showing them: new ones each time, then one that keeps changing. Goes through all views.
    /// cargo test --profile fast -p control-center leaks -- --ignored --nocapture
    #[test]
    #[ignore = "takes up to three minutes, and no copy of the app may run"]
    fn panels_leave_nothing() {
        let session = start().unwrap().expect("another copy is running");
        let (g, control) = (Gfx::new().unwrap(), session.id());
        let theme = Theme::new(&platform::theme::read(), &Default::default());
        let place = Place { view: View::Panel, monitor: platform::shell::monitors()[0], top: 8., keyboard: false, back: 0, from: None };
        let cover = Arc::new(Cover { size: (96, 96), pixels: [40, 120, 220, 255].repeat(96 * 96) });
        let fill = |p: &mut Panel, n: u32| {
            let mut s = laptop();
            s.brightness = Some((n % 100) as u8);
            if let Some(m) = &mut s.media { m.cover = Some(cover.clone()) }
            // Comes and goes, so the panel also changes its height.
            if n.is_multiple_of(3) { s.media = None }
            let view = VIEWS[(n % 6) as usize];
            show(view, &s, &notes(n % 4), None, |f| { let (items, w, h) = f.layout(); p.fill(&g, &theme, items, w, h).unwrap() })
        };
        let mut kept = Panel::new(&g, &theme, place).unwrap();
        let mut opening = |n: u32| { let mut p = Panel::new(&g, &theme, place).unwrap(); fill(&mut p, n); p.sheet.grow(&g, &theme, p.opener()).unwrap() };
        let mut changing = |n: u32| for i in 0..4 { fill(&mut kept, n + i) };
        let kinds: [(&str, &mut dyn FnMut(u32)); 2] = [("opening", &mut opening), ("changing", &mut changing)];
        let mut worst: f32 = 0.;
        for (name, make) in kinds {
            let mut at = vec![];
            for _ in 0..24 { for n in 0..60 { make(n); settle(control, 15) } settle(control, 800); at.push(memory()) }
            // The first rounds fill caches. After that a round can be 10 MB above or below the next, so only the
            // trend through all of them tells something: the line with the smallest squares.
            let late = &at[2..];
            let (n, mean) = (late.len() as f32, late.iter().sum::<i64>() as f32 / late.len() as f32);
            let (mut up, mut wide) = (0., 0.);
            for (i, kb) in late.iter().enumerate() { let x = i as f32 - (n - 1.) / 2.; up += x * (*kb as f32 - mean); wide += x * x }
            let each = up / wide / 60.;
            println!("{name}: {each:.1} KB each at the end ({at:?} KB)");
            worst = worst.max(each);
        }
        assert!(worst < 20., "something leaves {worst} KB behind each time");
    }
}
