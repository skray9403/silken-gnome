//! A glass panel that can grow out of the place it was opened from, or change its shape.
use crate::glass::{Glass, rounded};
use crate::look::Spring;
use crate::motion::{fade, follow, jump, spring, v2};
use crate::theme::Theme;
use platform::comp::*;
use platform::gfx::Gfx;
use platform::{Interface, Result, h};
use std::cell::Cell;

/// Left, top, width and height.
type Area = [f32; 4];

pub struct Sheet {
    pub glass: Glass,
    /// For what is on the panel. It stays in its final place while the glass moves, and is cut off where the glass ends.
    pub on: ContainerVisual,
    /// Where the glass is now as `x`, `y`, `w` and `h`, and where it will be once nothing moves as `tox` and `toy`.
    /// Windows doesn't tell capital letters in these names from small ones.
    p: CompositionPropertySet,
    area: Cell<Option<Area>>,
    /// It has been animated, and may still be moving.
    moved: Cell<bool>,
    _radius: f32,
}

/// Where a panel starts to grow: near `from`, the point it was opened at, and smaller, but never too small for its round corners and shadow.
#[cfg(test)]
fn seed(from: (f32, f32), [x, y, w, h]: Area, radius: f32) -> Area {
    let least = 3. * radius;
    let (sw, sh) = ((w * 0.94).max(least).min(w), (h * 0.88).max(least).min(h));
    let part = |p: f32, at: f32, long: f32| if long > 0. { ((p - at) / long).clamp(0., 1.) } else { 0. };
    [x + part(from.0, x, w) * (w - sw), y + part(from.1, y, h) * (h - sh), sw, sh]
}

impl Sheet {
    pub fn new(g: &Gfx, glass: Glass, radius: f32) -> Result<Self> {
        let c = &g.comp;
        let me: CompositionObject = glass.root.cast()?;
        let p = c.CreatePropertySet()?;
        for n in [h!("x"), h!("y"), h!("w"), h!("h"), h!("tox"), h!("toy")] { p.InsertScalar(n, 0.)? }
        let props: CompositionObject = p.cast()?;
        // On whole pixels, as the thin border flickers in between.
        follow(c, &glass.root, "Offset", "Vector3(Round(p.x), Round(p.y), 0)", &[("p", &props)], &[])?;
        follow(c, &glass.root, "Size", "Vector2(Round(p.x + p.w) - Round(p.x), Round(p.y + p.h) - Round(p.y))", &[("p", &props)], &[])?;
        let cut = c.CreateContainerVisual()?;
        cut.SetRelativeSizeAdjustment(v2(1., 1.))?;
        cut.SetClip(&rounded(c, &me, radius)?)?;
        let on = c.CreateContainerVisual()?;
        follow(c, &on, "Offset", "Vector3(p.tox - Round(p.x), p.toy - Round(p.y), 0)", &[("p", &props)], &[])?;
        cut.Children()?.InsertAtTop(&on)?;
        glass.root.Children()?.InsertAtTop(&cut)?;
        Ok(Self { glass, on, p, area: Cell::new(None), moved: Cell::new(false), _radius: radius })
    }

    /// Puts the panel somewhere at once.
    pub fn place(&self, g: &Gfx, a: Area) -> Result<()> { self.travel(g, a, Spring { period: 1, damping: 1. }, false) }
    /// Changes the shape from whatever it is now, or puts it there if it hasn't been anywhere yet.
    pub fn travel(&self, g: &Gfx, a: Area, s: Spring, animate: bool) -> Result<()> {
        let was = self.area.replace(Some(a));
        if animate && was == Some(a) { return Ok(()) }
        self.p.InsertScalar(h!("tox"), a[0])?;
        self.p.InsertScalar(h!("toy"), a[1])?;
        self.go(g, a, s, animate && was.is_some())
    }
    fn go(&self, g: &Gfx, a: Area, s: Spring, animate: bool) -> Result<()> {
        let moved = self.moved.replace(self.moved.get() || animate);
        for (n, to) in ["x", "y", "w", "h"].into_iter().zip(a) { if moved && !animate { jump(&g.comp, &self.p, n, to)? } else { spring(&g.comp, &self.p, n, to, s, animate)? } }
        Ok(())
    }

    /// Call once the panel has its place. Clean GNOME/macOS micro-slide + opacity fade (no sweeping box-resize).
    pub fn grow(&self, g: &Gfx, t: &Theme, from: (f32, f32)) -> Result<()> {
        let (Some(a), true) = (self.area.get(), t.animate) else { return Ok(()) };
        let dy = if from.1 > a[1] + a[3] * 0.5 { 8. } else { -8. };
        self.go(g, [a[0], a[1] + dy, a[2], a[3]], t.springs.panel, false)?;
        self.go(g, a, t.springs.panel, true)?;
        self.glass.root.SetOpacity(0.)?;
        fade(&g.comp, &self.glass.root.cast()?, 1., t.time.open)?;
        self.on.SetOpacity(1.)?;
        Ok(())
    }
    /// Clean GNOME/macOS micro-slide + opacity fade out.
    pub fn shrink(&self, g: &Gfx, t: &Theme, from: (f32, f32)) -> Result<()> {
        let (Some(a), true) = (self.area.get(), t.animate) else { return Ok(()) };
        let dy = if from.1 > a[1] + a[3] * 0.5 { 6. } else { -6. };
        self.go(g, [a[0], a[1] + dy, a[2], a[3]], t.springs.leave, true)?;
        fade(&g.comp, &self.glass.root.cast()?, 0., t.time.close)
    }
}

#[cfg(test)]
mod tests {
    use super::seed;
    #[test]
    fn grows_from_where_it_was_opened_and_stays_inside() {
        let whole = [32., 8., 360., 400.];
        for (px, py) in [(32., 8.), (212., 8.), (392., 408.), (900., -50.), (212., 208.)] {
            let [x, y, w, h] = seed((px, py), whole, 22.);
            assert!(x >= 32. && y >= 8. && x + w <= 392.01 && y + h <= 408.01 && w >= 46. && h >= 46., "{px} {py}: {x} {y} {w} {h}");
            if (32. ..=392.).contains(&px) { assert!(x <= px && x + w >= px, "the opener is above the small panel") }
        }
        // A panel that is smaller than its own corners starts at full size.
        assert_eq!(seed((0., 0.), [0., 0., 30., 30.], 22.), [0., 0., 30., 30.]);
    }
}
