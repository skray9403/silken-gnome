//! One monitor's share of the overview.
use crate::Icons;
use platform::access::{Access, Control, Role, State};
use platform::comp::*;
use platform::files::Thumb;
use platform::gfx::{Align, Canvas, Font, Gfx, Scene};
use platform::shell::Monitor;
use platform::system::Desktop;
use platform::window::{Keys, Kind, Surface};
use platform::{Interface, Rect, Result, WinId};
use shell_core::apps::{Handle, Window};
use shell_core::edit::Line;
use shell_core::layout::contain;
use shell_core::overview::{Area, Room, Tile, arrange, short};
use shell_core::pointer::Pointer;
use std::cell::Cell;
use ui::{Theme, paint};
use ui::glass::backdrop;
use ui::motion::{fade, resize, slide, v2, v3};

/// Free space around the cards. The field for typing is above them, and what the keys do is below.
const SIDE: f32 = 48.;
const TOP: f32 = 112.;
const BOTTOM: f32 = 44.;
const GAP: f32 = 20.;
const CAPTION: f32 = 46.;
const PAD: f32 = 8.;
/// How large a window may be at most, compared with its real size.
const LARGEST: f32 = 0.6;
/// How far the highlight reaches around a card.
const RING: f32 = 4.;
const SMALL_ICON: f32 = 24.;
const LARGE_ICON: f32 = 64.;
const BUTTON: f32 = 28.;
/// Where a minimised window's picture would be, as a share of the monitor.
const BLANK: (f32, f32) = (0.36, 0.36);
const WS_BAR: (f32, f32) = (244., 34.);
const FIND: (f32, f32) = (320., 36.);
const HINT: (f32, f32) = (620., 28.);
/// The list in the accessibility tree. Windows use the ids below it.
const LIST: u64 = 9_999;
pub const FIELD: u64 = 9_998;

/// What assistive tools hear about one window.
pub struct Said { pub id: u64, pub name: String, pub screen: usize, pub place: Area, pub button: Area }

pub struct Screen {
    // Pictures must go before the window they are drawn in.
    thumbs: Vec<(Handle, Thumb, Rect)>,
    access: Access,
    scene: Scene,
    surface: Surface,
    pub monitor: Monitor,
    main: bool,
    /// Open only as long as Alt is held.
    held: bool,
    /// Not to be seen yet.
    waiting: bool,
    animate: Option<u32>,
    comp: Compositor,
    ring: SpriteVisual,
    content: ContainerVisual,
    button: SpriteVisual,
    cross: [CompositionSurfaceBrush; 2],
    hint: SpriteVisual,
    card: CompositionNineGridBrush,
    ws_bar: SpriteVisual,
    ws_rect: Area,
    find: SpriteVisual,
    /// Each window's icons and their sizes: beside its title, and in place of a picture that Windows doesn't have.
    icons: Vec<Vec<(u32, SpriteVisual)>>,
    lit: Cell<Option<usize>>,
    /// In client pixels.
    tiles: Vec<Tile>,
    pub pointer: Pointer,
}

fn inside([x, y, w, h]: Area, a: f32, b: f32) -> bool { a >= x && a < x + w && b >= y && b < y + h }
fn pixels([x, y, w, h]: Area) -> Rect { Rect::new(x.round() as i32, y.round() as i32, (x + w).round() as i32, (y + h).round() as i32) }

impl Screen {
    pub fn new(g: &Gfx, t: &Theme, monitor: Monitor, main: bool, held: bool) -> Result<Self> {
        let s = monitor.scale;
        // Only one window can have the keyboard. Clicks on the others must not take it away.
        let surface = Surface::new(if main { Kind::Popup } else { Kind::Panel }, "Window overview")?;
        let access = Access::new(&surface);
        let scene = g.scene(&surface)?;
        let all = scene.root.Children()?;
        all.InsertAtTop(&backdrop(g, t)?)?;

        // Small stretched pictures, so that neither many cards nor moving the highlight cost much.
        let stretched = |round: f32, f: &dyn Fn(&Canvas, f32) -> Result<()>| -> Result<CompositionNineGridBrush> {
            let side = (2. * round + 12. * s).round();
            let img = g.draw(side, side, |c| f(c, side))?;
            img.SetStretch(CompositionStretch::Fill)?;
            let nine = g.comp.CreateNineGridBrush()?;
            nine.SetSource(&img)?;
            nine.SetInsets((round + 4. * s).round())?;
            Ok(nine)
        };
        let round = t.radius.card * s;
        let card = stretched(round, &|c, side| {
            c.fill([0., 0., side, side], round, t.card)?;
            if t.contrast { paint::outline(c, [0., 0., side, side], round, s, t.edge)? }
            Ok(())
        })?;
        // The card covers all of it but the edge.
        let nine = stretched(round + RING * s, &|c, side| c.fill([0., 0., side, side], round + RING * s, t.accent))?;
        let ring = g.comp.CreateSpriteVisual()?;
        ring.SetBrush(&nine)?;
        ring.SetIsVisible(false)?;
        all.InsertAtTop(&ring)?;
        let content = g.comp.CreateContainerVisual()?;
        content.SetRelativeSizeAdjustment(v2(1., 1.))?;
        all.InsertAtTop(&content)?;

        let b = (BUTTON * s).round();
        let cross = |hot: bool| g.draw(b, b, |c| {
            if hot { c.fill([0., 0., b, b], b / 2., t.accent)? }
            c.text("\u{E8BB}", Font::Icon, 11. * s, [0., 0., b, b], Align::Center, if hot { t.on_accent } else { t.text })
        });
        let cross = [cross(false)?, cross(true)?];
        let button = g.comp.CreateSpriteVisual()?;
        button.SetSize(v2(b, b))?;
        button.SetIsVisible(false)?;
        all.InsertAtTop(&button)?;

        let wide = monitor.rect.width() as f32;
        let (w, h) = ((HINT.0 * s).min(wide).round(), (HINT.1 * s).round());
        let hint = g.comp.CreateSpriteVisual()?;
        let keys = if held { "Let go of Alt to switch  \u{2022}  Arrow keys choose  \u{2022}  Delete closes the window" } else { "Enter switches  \u{2022}  Delete closes the window  \u{2022}  Esc goes back" };
        if main { hint.SetBrush(&g.draw(w, h, |c| c.text(keys, Font::Text, t.size.small * s, [0., 0., w, h], Align::Center, t.text))?)? }
        hint.SetSize(v2(w, h))?;
        hint.SetOffset(v3(((wide - w) / 2.).round(), (monitor.rect.height() as f32 - h - 8. * s).round()))?;
        hint.SetIsVisible(false)?;
        all.InsertAtTop(&hint)?;
        let (ww, wh) = ((WS_BAR.0 * s).round(), (WS_BAR.1 * s).round());
        let (wx, wy) = (((wide - ww) / 2.).round(), (14. * s).round());
        let ws_rect = [wx, wy, ww, wh];
        let ws_bar = g.comp.CreateSpriteVisual()?;
        ws_bar.SetSize(v2(ww, wh))?;
        ws_bar.SetOffset(v3(wx, wy))?;
        if main && !held {
            ws_bar.SetBrush(&g.draw(ww, wh, |c| {
                let r = wh / 2.;
                c.fill([0., 0., ww, wh], r, t.card)?;
                paint::outline(c, [0., 0., ww, wh], r, s.round().max(1.), t.line)?;
                let btn = (38. * s).round();
                c.text("\u{E76B}", Font::Icon, 11. * s, [4. * s, 0., btn, wh], Align::Center, t.text)?;
                c.text("Workspaces", Font::Bold, t.size.small * s, [btn + 4. * s, 0., ww - 3. * btn - 8. * s, wh], Align::Center, t.text2)?;
                c.text("\u{E76C}", Font::Icon, 11. * s, [ww - 2. * btn - 4. * s, 0., btn, wh], Align::Center, t.text)?;
                c.fill([ww - btn - 4. * s, 7. * s, s.round().max(1.), wh - 14. * s], 0., t.line)?;
                c.text("\u{E710}", Font::Icon, 12. * s, [ww - btn - 2. * s, 0., btn, wh], Align::Center, t.accent)
            })?)?;
        } else {
            ws_bar.SetIsVisible(false)?;
        }
        all.InsertAtTop(&ws_bar)?;
        let (w, h) = ((FIND.0 * s).round(), (FIND.1 * s).round());
        let find = g.comp.CreateSpriteVisual()?;
        find.SetSize(v2(w, h))?;
        find.SetOffset(v3(((wide - w) / 2.).round(), (58. * s).round()))?;
        all.InsertAtTop(&find)?;
        if main && !held { surface.keys(Keys::Typing) }
        surface.place(monitor.rect);
        let me = Self { thumbs: vec![], access, scene, surface, monitor, main, held, waiting: held, animate: t.animate.then_some(t.time.open), comp: g.comp.clone(), ring, content, button, cross, hint, card, ws_bar, ws_rect, find, icons: vec![], lit: Cell::new(None), tiles: vec![], pointer: Pointer::default() };
        me.typed(g, t, "")?;
        Ok(me)
    }

    pub fn id(&self) -> WinId { self.surface.id() }
    pub fn root(&self) -> Result<Visual> { self.scene.root.cast() }
    /// The sizes that a window's icon is needed in.
    pub fn icons(&self, at: usize) -> impl Iterator<Item = u32> { self.icons[at].iter().map(|i| i.0) }
    pub fn set_icon(&self, at: usize, size: u32, b: &CompositionSurfaceBrush) -> Result<()> {
        for i in self.icons[at].iter().filter(|i| i.0 == size) { i.1.SetBrush(b)? }
        Ok(())
    }

    /// Shows these windows. If there are none on any monitor, `none` says so.
    pub fn fill(&mut self, g: &Gfx, t: &Theme, list: &[&Window], icons: &Icons, none: Option<&str>) -> Result<()> {
        let s = self.monitor.scale;
        let (w, h) = (self.monitor.rect.width() as f32, self.monitor.rect.height() as f32);
        self.thumbs.retain(|x| list.iter().any(|w| w.handle == x.0 && !w.minimized));
        for w in list.iter().filter(|w| !w.minimized) {
            if !self.thumbs.iter().any(|x| x.0 == w.handle) && let Some(p) = Thumb::new(&self.surface, w.handle) { self.thumbs.push((w.handle, p, Rect::default())) }
        }
        let sizes: Vec<_> = list.iter().map(|w| self.thumbs.iter().find(|x| x.0 == w.handle).map(|x| x.1.size()).filter(|z| z.0 > 0 && z.1 > 0)).collect();
        let area = [SIDE * s, TOP * s, w - 2. * SIDE * s, h - (TOP + BOTTOM) * s];
        let shapes: Vec<_> = sizes.iter().map(|z| z.map_or((w * BLANK.0, h * BLANK.1), |z| (z.0 as f32, z.1 as f32))).collect();
        self.tiles = arrange(&shapes, &Room { area, gap: GAP * s, caption: CAPTION * s, pad: PAD * s, largest: LARGEST, narrowest: 190. * s });

        let all = self.content.Children()?;
        all.RemoveAll()?;
        self.icons.clear();
        let sprite = |[x, y, w, h]: Area| -> Result<SpriteVisual> {
            let v = g.comp.CreateSpriteVisual()?;
            v.SetOffset(v3(x.round(), y.round()))?;
            v.SetSize(v2(w.round(), h.round()))?;
            all.InsertAtTop(&v)?;
            Ok(v)
        };
        if let Some(none) = none {
            let (tw, th) = (500. * s, 40. * s);
            sprite([(w - tw) / 2., (h - th) / 2., tw, th])?.SetBrush(&g.draw(tw.round(), th.round(), |c| c.text(none, Font::Text, t.size.input * s, [0., 0., tw, th], Align::Center, t.text))?)?;
        }
        for (i, (win, tile)) in list.iter().zip(&self.tiles).enumerate() {
            sprite(tile.whole)?.SetBrush(&self.card)?;
            let mut mine = vec![];
            let mut icon = |d: f32, x: f32, y: f32| -> Result<()> {
                let v = sprite([x, y, d, d])?;
                if let Some(b) = icons.get(&(win.app.key.clone(), d as u32)) { v.SetBrush(b)? }
                mine.push((d as u32, v));
                Ok(())
            };
            let [x, y, tw, high] = tile.head;
            let d = (SMALL_ICON * s).round();
            let left = x + (PAD + 4.) * s;
            icon(d, left, y + (high - d) / 2.)?;
            // The button gets its own room, so a long title never runs under it.
            let from = left + d + 9. * s;
            let (wide, high) = ((x + tw - (PAD + BUTTON + 4.) * s - from).max(1.).round(), high.round());
            let (name, title) = said(win);
            sprite([from, y, wide, high])?.SetBrush(&g.draw(wide, high, |c| header(c, t, name, title, wide, high, s))?)?;

            let [px, py, pw, ph] = tile.picture;
            if let Some(z) = sizes[i] {
                if let Some(x) = self.thumbs.iter_mut().find(|x| x.0 == win.handle) { x.2 = pixels(contain((z.0 as f32, z.1 as f32), tile.picture)) }
            } else {
                // Windows has no picture of it.
                let note = win.minimized && ph > (LARGE_ICON + 50.) * s;
                let d = (LARGE_ICON * s).min(ph * 0.7).min(pw * 0.7).round();
                icon(d, px + (pw - d) / 2., py + (ph - d) / 2. - if note { 12. * s } else { 0. })?;
                if note {
                    let (nw, nh) = (pw.round(), (24. * s).round());
                    sprite([px, py + (ph + d) / 2. - 4. * s, nw, nh])?.SetBrush(&g.draw(nw, nh, |c| c.text("Minimised", Font::Text, t.size.small * s, [0., 0., nw, nh], Align::Center, t.text2))?)?;
                }
            }
            self.icons.push(mine);
        }
        if !self.waiting { self.place_pictures() }
        Ok(())
    }
    fn place_pictures(&self) { for x in &self.thumbs { x.1.place(x.2) } }

    /// Shows what is being typed.
    pub fn typed(&self, g: &Gfx, t: &Theme, text: &str) -> Result<()> {
        if !self.main || self.held { return Ok(()) }
        let s = self.monitor.scale;
        let (w, h) = ((FIND.0 * s).round(), (FIND.1 * s).round());
        self.find.SetBrush(&g.draw(w, h, |c| field(g, c, t, text, w, h, s))?)
    }

    fn button_at(&self, at: usize) -> Area {
        let (s, [x, y, w, h]) = (self.monitor.scale, self.tiles[at].head);
        let b = (BUTTON * s).round();
        [(x + w - b - PAD * s).round(), (y + (h - b) / 2.).round(), b, b]
    }
    fn on_screen(&self, [x, y, w, h]: Area) -> Area { [x + self.monitor.rect.left as f32, y + self.monitor.rect.top as f32, w, h] }
    /// Where a window's card is, in screen pixels.
    pub fn place(&self, at: usize) -> Area { self.on_screen(self.tiles[at].whole) }
    pub fn button_place(&self, at: usize) -> Area { self.on_screen(self.button_at(at)) }

    /// Virtual desktop button hit-test on the top workspace switcher strip.
    pub fn desktop_at(&self, x: i32, y: i32) -> Option<Desktop> {
        if !self.main || self.held { return None }
        let (x, y) = (x as f32, y as f32);
        if !inside(self.ws_rect, x, y) { return None }
        let s = self.monitor.scale;
        let btn = (38. * s).round();
        let rx = x - self.ws_rect[0];
        let ww = self.ws_rect[2];
        if rx < btn + 6. * s { Some(Desktop::Previous) }
        else if rx >= ww - btn - 4. * s { Some(Desktop::New) }
        else if rx >= ww - 2. * btn - 6. * s { Some(Desktop::Next) }
        else { None }
    }

    /// The window at a point, and whether that is on its close button.
    pub fn at(&self, x: i32, y: i32) -> Option<(usize, bool)> {
        let (x, y, r) = (x as f32, y as f32, RING * self.monitor.scale);
        let i = self.tiles.iter().position(|t| inside([t.whole[0] - r, t.whole[1] - r, t.whole[2] + 2. * r, t.whole[3] + 2. * r], x, y))?;
        // A finger could hit the button before it is shown.
        Some((i, self.lit.get() == Some(i) && inside(self.button_at(i), x, y)))
    }

    /// Highlights a window, or its close button.
    pub fn light(&self, to: Option<(usize, bool)>, keyboard: bool) -> Result<()> {
        let was = self.lit.replace(to.map(|l| l.0));
        self.ring.SetIsVisible(to.is_some())?;
        self.button.SetIsVisible(to.is_some())?;
        self.hint.SetIsVisible(self.main && keyboard)?;
        let Some((i, close)) = to else { return Ok(()) };
        let (r, [x, y, w, h]) = ((RING * self.monitor.scale).round(), self.tiles[i].whole);
        // It glides from one window to the next, but comes to the first one at once.
        if was != Some(i) {
            let moves = was.is_some() && self.animate.is_some();
            let (v, time) = (self.ring.cast::<Visual>()?, self.animate.unwrap_or(0) * 2 / 3);
            slide(&self.comp, &v, v3(x.round() - r, y.round() - r), time, moves)?;
            resize(&self.comp, &v, w.round() + 2. * r, h.round() + 2. * r, time, moves)?;
        }
        let [x, y, ..] = self.button_at(i);
        self.button.SetOffset(v3(x, y))?;
        self.button.SetBrush(&self.cross[close as usize])
    }

    /// Takes the keyboard. If this is [`Self::waiting`], nothing can be seen until [`Self::reveal`].
    pub fn show(&mut self, t: &Theme) -> Result<()> {
        if self.waiting && !self.main { return Ok(()) }
        self.scene.root.SetOpacity(if self.waiting || t.animate { 0. } else { 1. })?;
        self.surface.show(true);
        if self.main { self.surface.activate(); }
        if self.waiting || !t.animate { return Ok(()) }
        fade(&self.comp, &self.root()?, 1., t.time.open * 3 / 4)
    }
    pub fn reveal(&mut self, t: &Theme) -> Result<()> {
        if !std::mem::take(&mut self.waiting) { return Ok(()) }
        self.place_pictures();
        if !self.main { return self.show(t) }
        if t.animate { fade(&self.comp, &self.root()?, 1., t.time.open / 2) } else { self.scene.root.SetOpacity(1.) }
    }
    /// Removes the live pictures, which can't fade.
    pub fn empty(&mut self) { let _ = &self.ws_bar; self.thumbs.clear() }

    /// Describes the windows, or only those on monitor `only`.
    pub fn tell(&mut self, all: &[Said], only: Option<usize>, focus: u64, typed: &str) {
        let (l, t) = (self.monitor.rect.left as f32, self.monitor.rect.top as f32);
        let here = |[x, y, w, h]: Area| pixels([x - l, y - t, w, h]);
        let none = if typed.is_empty() { "No open windows" } else { NOTHING };
        let mut c = vec![Control::new(LIST, "Open windows", Role::ListBox, Rect::new(0, 0, self.monitor.rect.width(), self.monitor.rect.height()))];
        for x in all.iter().filter(|x| only.is_none_or(|o| x.screen == o)) {
            c.push(Control::new(x.id, x.name.clone(), Role::ListBoxOption, here(x.place)).state(State::Chosen(focus == x.id)).help("Press Delete to close it").inside(LIST));
            c.push(Control::new(x.id + 1, format!("Close {}", x.name), Role::Button, here(x.button)));
        }
        if all.is_empty() { c = vec![Control::new(LIST, none, Role::Label, Rect::new(0, 0, self.monitor.rect.width(), self.monitor.rect.height())).state(State::Live)] }
        if self.main && !self.held {
            let s = self.monitor.scale;
            let place = pixels([(self.monitor.rect.width() as f32 - FIND.0 * s) / 2., 20. * s, FIND.0 * s, FIND.1 * s]);
            c.push(Control::new(FIELD, "Find a window", Role::TextInput, place).state(State::Text { line: Line::new(typed), hint: TYPE.into() }));
        }
        self.access.set("Window overview", Role::Dialog, &c, focus);
    }
}

/// What stands beside a window's icon: the app, and the title if that says more.
fn said(w: &Window) -> (&str, &str) {
    let title = short(&w.title, &w.app.name);
    if w.app.name.is_empty() { (title, "") } else { (&w.app.name, title) }
}

pub const NOTHING: &str = "No window matches";
const TYPE: &str = "Type to find a window";

/// The app's name with the window's title below it, or only one line if there is no more to say or no room.
fn header(c: &Canvas, t: &Theme, name: &str, title: &str, w: f32, h: f32, s: f32) -> Result<()> {
    if h < 38. * s || title.is_empty() { return c.text(if title.is_empty() { name } else { title }, Font::Bold, t.size.body * s, [0., 0., w, h], Align::Left, t.text) }
    let (a, b) = (18. * s, 17. * s);
    let y = (h - a - b) / 2. + s;
    c.text(name, Font::Bold, t.size.body * s, [0., y, w, a], Align::Left, t.text)?;
    c.text(title, Font::Text, t.size.small * s, [0., y + a, w, b], Align::Left, t.text2)
}

/// The field at the top. The end of a long text stays in view.
fn field(g: &Gfx, c: &Canvas, t: &Theme, text: &str, w: f32, h: f32, s: f32) -> Result<()> {
    c.fill([0., 0., w, h], h / 2., t.card)?;
    if t.contrast || !text.is_empty() { paint::outline(c, [0., 0., w, h], h / 2., if text.is_empty() { 1. } else { 2. } * s, if text.is_empty() { t.edge } else { t.accent })? }
    let (px, left) = (t.size.list * s, 40. * s);
    c.text("\u{E721}", Font::Icon, 14. * s, [12. * s, 0., 20. * s, h], Align::Center, t.text2)?;
    if text.is_empty() { return c.text(TYPE, Font::Text, px, [left, 0., w - left - 16. * s, h], Align::Left, t.text2) }
    let (long, room) = (g.text_at(text, Font::Text, px, text.len()), w - left - 20. * s);
    let from = (long - room).max(0.);
    c.within([left, 0., room + 4. * s, h], |c| {
        c.text(text, Font::Text, px, [left - from, 0., long + 40. * s, h], Align::Left, t.text)?;
        // It doesn't blink, because each blink would mean drawing the screen again.
        c.fill([(left + long - from + s).round(), 9. * s, (1.5 * s).max(1.).round(), h - 18. * s], 0., t.text)
    })
}

/// The same places and the same drawing as on the screen, for looking at without one.
#[cfg(test)]
pub fn sketch(g: &Gfx, c: &Canvas, t: &Theme, [w, h]: [f32; 2], s: f32, typed: &str) -> Result<()> {
    let some = [("Google Chrome", "Quarterly numbers - Google Chrome", 1.6), ("Notepad", "Shopping notes.txt - Notepad", 1.2), ("Visual Studio Code", "main.rs - a project with quite a long name - Visual Studio Code", 1.6), ("Settings", "Settings", 1.4), ("File Explorer", "Downloads", 1.5), ("Spotify", "A song", 0.8), ("Word", "Letter - Word", 1.7)];
    let shapes: Vec<_> = some.iter().map(|x| (900. * x.2, 900.)).collect();
    let tiles = arrange(&shapes, &Room { area: [SIDE * s, TOP * s, w - 2. * SIDE * s, h - (TOP + BOTTOM) * s], gap: GAP * s, caption: CAPTION * s, pad: PAD * s, largest: LARGEST, narrowest: 190. * s });
    c.fill([0., 0., w, h], 0., t.veil.over([0.35, 0.45, 0.6]))?;
    let (fw, fh) = (FIND.0 * s, FIND.1 * s);
    c.at([(w - fw) / 2., 20. * s], |c| field(g, c, t, typed, fw, fh, s))?;
    for (i, (tile, x)) in tiles.iter().zip(some).enumerate() {
        let [l, u, wide, high] = tile.whole;
        let r = RING * s;
        if i == 1 { c.fill([l - r, u - r, wide + 2. * r, high + 2. * r], t.radius.card * s + r, t.accent)? }
        c.fill(tile.whole, t.radius.card * s, t.card)?;
        let hue = i as f32 / 7.;
        c.fill(tile.picture, 0., [0.3 + 0.5 * hue, 0.6 - 0.3 * hue, 0.7, 1.])?;
        let (d, from) = (SMALL_ICON * s, (PAD + 4.) * s);
        c.fill([l + from, u + (tile.head[3] - d) / 2., d, d], 6. * s, [0.8 - 0.5 * hue, 0.5, 0.3 + 0.5 * hue, 1.])?;
        let from = from + d + 9. * s;
        let room = wide - from - (PAD + BUTTON + 4.) * s;
        c.at([l + from, u], |c| header(c, t, x.0, short(x.1, x.0), room, tile.head[3], s))?;
        if i == 1 { c.text("\u{E8BB}", Font::Icon, 11. * s, [l + wide - (PAD + BUTTON) * s, u, BUTTON * s, tile.head[3]], Align::Center, t.text)? }
    }
    Ok(())
}
