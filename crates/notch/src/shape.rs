//! The shape itself, in the solid colour of the panels. It hangs from the top edge of the screen or floats just below it, and springs from one size to another.
use platform::comp::*;
use platform::gfx::Gfx;
use platform::{Interface, Result, h};
use shell_core::pixels::cover;
use std::cell::Cell;
use ui::glass::{around, around_low, rounded};
use ui::motion::{follow, jump, spring, v2, v3};
use ui::Theme;
use crate::content::{HIGH, OPEN, RAIL};

/// Width, height, corner radius and distance from the top edge, in physical pixels. Where along the edge it is comes separately.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form { pub w: f32, pub h: f32, pub r: f32, pub top: f32 }

/// How far the shape flares out where it meets the edge of the screen, at 100% scaling.
pub const EAR: f32 = 9.;
/// Between these heights the flat shadow of the closed notch gives way to the one of a panel.
const SHADOW: [f32; 2] = [56., 150.];

pub struct Shape {
    /// Its corner is at the top edge, where the middle of the shape is.
    pub root: ContainerVisual,
    /// As large as the shape, which cuts off what is on it.
    body: ContainerVisual,
    /// The size now as `w`, `h`, `r` and `top`, and its place along the edge as `x`.
    p: CompositionPropertySet,
    /// Holds the buttons for the pages. It follows the lower edge, and can only be seen when the shape is nearly open.
    pub rail: ContainerVisual,
    form: Cell<Option<Form>>,
    /// It has been animated, and may still be moving.
    moved: Cell<bool>,
    /// The same two for its place along the edge.
    x: Cell<Option<f32>>,
    slid: Cell<bool>,
    /// The left and the right flare, if it has any, with their size.
    ears: Vec<SpriteVisual>,
    ear: u32,
    colour: Cell<[f32; 4]>,
}

impl Shape {
    pub fn new(g: &Gfx, t: &Theme, floating: bool, s: f32) -> Result<Self> {
        let c = &g.comp;
        let p = c.CreatePropertySet()?;
        for n in [h!("w"), h!("h"), h!("r"), h!("top"), h!("x")] { p.InsertScalar(n, 0.)? }
        let props: CompositionObject = p.cast()?;
        let o = [("p", &props)];
        let root = c.CreateContainerVisual()?;
        follow(c, &root, "Offset", "Vector3(Round(p.x), 0, 0)", &o, &[])?;

        // The same amount on both sides of the middle, and on whole pixels.
        let body = c.CreateContainerVisual()?;
        // Hanging, it may go up behind the edge but never swing away from it.
        let top = if floating { "Round(p.top)" } else { "Min(Round(p.top), 0)" };
        follow(c, &body, "Offset", &format!("Vector3(-Round(p.w / 2), {top}, 0)"), &o, &[])?;
        follow(c, &body, "Size", "Vector2(2 * Round(p.w / 2), Max(Round(p.h), 0))", &o, &[])?;
        let clip = rounded(c, &body.cast()?, 0.)?;
        // Corners can't be larger than the shape is at this moment.
        let most = if floating { "0.5" } else { "1" };
        let radius = format!("Max(Min(p.r, p.h * {most}), 0)");
        // Windows animates the two numbers of a radius, but not both at once.
        if clip.cast::<RectangleClip>().is_ok() {
            for corner in ["BottomLeft", "BottomRight", "TopLeft", "TopRight"].into_iter().take(if floating { 4 } else { 2 }) {
                for way in ["X", "Y"] { follow(c, &clip, &format!("{corner}Radius{way}"), &radius, &o, &[])? }
            }
        }
        body.SetClip(&clip)?;
        let fill = c.CreateSpriteVisual()?;
        fill.SetRelativeSizeAdjustment(v2(1., 1.))?;
        fill.SetBrush(&g.solid(t.solid)?)?;
        body.Children()?.InsertAtTop(&fill)?;

        // Hanging, the picture of the shadow begins above the screen, so there is none along the edge.
        let all = root.Children()?;
        let up = if floating { 0. } else { (2. * t.radius.panel * s).round() };
        let mut frames = vec![];
        for low in [true, false] {
            // In high contrast there is only the outline, the same at every size.
            if low && t.contrast { continue }
            let (brush, m) = if low { around_low(g, t, if floating { HIGH / 2. } else { CLOSED_ROUND } * s, s)? } else { around(g, t, if t.contrast { CLOSED_ROUND } else { t.radius.panel } * s, s)? };
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&brush)?;
            follow(c, &v, "Offset", &format!("Vector3(-Round(p.w / 2) - m, {top} - m - up, 0)"), &o, &[("m", m), ("up", up)])?;
            follow(c, &v, "Size", "Vector2(2 * Round(p.w / 2) + 2 * m, Max(Round(p.h), 0) + 2 * m + up)", &o, &[("m", m), ("up", up)])?;
            if !t.contrast { follow(c, &v, "Opacity", if low { "1 - Clamp((p.h - lo) / (hi - lo), 0, 1)" } else { "Clamp((p.h - lo) / (hi - lo), 0, 1)" }, &o, &[("lo", SHADOW[0] * s), ("hi", SHADOW[1] * s)])? }
            all.InsertAtTop(&v)?;
            frames.push(v);
        }
        let n = (EAR * s).round().max(1.);
        let mut ears = vec![];
        if !floating && !t.contrast {
            for right in [false, true] {
                let ear = c.CreateSpriteVisual()?;
                ear.SetSize(v2(n, n))?;
                ear.SetBrush(&g.image(n as u32, &flare(n as u32, right, t.solid))?)?;
                follow(c, &ear, "Offset", &format!("Vector3({}, {top}, 0)", if right { "Round(p.w / 2)" } else { "-Round(p.w / 2) - n" }), &o, &[("n", n)])?;
                all.InsertAtTop(&ear)?;
                ears.push(ear);
            }
        }
        // Its corner is that of the open page, so what is on it has the places that the page gives it.
        let rail = c.CreateContainerVisual()?;
        let [wide, high] = OPEN.map(|n| (n * s).round());
        follow(c, &rail, "Offset", &format!("Vector3(-half, {top} + Round(p.h) - high, 0)"), &o, &[("half", (wide / 2.).round()), ("high", high)])?;
        follow(c, &rail, "Opacity", "Clamp((p.h - lo) / (high - lo), 0, 1)", &o, &[("lo", high * 0.7), ("high", high * 0.96)])?;
        all.InsertAtTop(&rail)?;
        all.InsertAtTop(&body)?;
        // The thin border lies on the fill, and is empty inside. Where the notch hangs from the edge, it would cut off the flares.
        if t.contrast || floating { for v in &frames { all.Remove(v)?; all.InsertAtTop(v)? } }
        Ok(Self { root, body, p, rail, form: Cell::new(None), moved: Cell::new(false), x: Cell::new(None), slid: Cell::new(false), ears, ear: n as u32, colour: Cell::new(t.solid) })
    }

    /// The flares belong to what is on the shape, which may have the colours of a cover.
    pub fn tint(&self, g: &Gfx, colour: [f32; 4]) -> Result<()> {
        if self.colour.replace(colour) == colour { return Ok(()) }
        for (ear, right) in self.ears.iter().zip([false, true]) { ear.SetBrush(&g.image(self.ear, &flare(self.ear, right, colour))?)? }
        Ok(())
    }

    /// The shadow and the edge of what the buttons lie on.
    pub fn under_rail(&self, g: &Gfx, t: &Theme, [x, y, w, h]: [f32; 4], s: f32) -> Result<()> {
        let (brush, m) = around_low(g, t, RAIL / 2. * s, s)?;
        let v = g.comp.CreateSpriteVisual()?;
        v.SetBrush(&brush)?;
        let [x, y, w, h] = [x, y, w, h].map(|n| (n * s).round());
        v.SetOffset(v3(x - m, y - m))?;
        v.SetSize(v2(w + 2. * m, h + 2. * m))?;
        self.rail.Children()?.InsertAtTop(&v)
    }

    /// Puts something on the shape that is `wide` pixels wide. It stays in the middle while the shape moves.
    pub fn hold(&self, g: &Gfx, v: &ContainerVisual, wide: f32) -> Result<()> {
        if v.Parent().is_err() { self.body.Children()?.InsertAtTop(v)? }
        follow(&g.comp, v, "Offset", "Vector3(Round(p.w / 2) - half, 0, 0)", &[("p", &self.p.cast()?)], &[("half", (wide / 2.).round())])
    }

    /// Changes from whatever it is now, or is there at once if it wasn't anywhere yet.
    pub fn go(&self, g: &Gfx, t: &Theme, f: Form) -> Result<()> {
        let was = self.form.replace(Some(f));
        if was == Some(f) { return Ok(()) }
        let animate = t.animate && was.is_some();
        let moved = self.moved.replace(self.moved.get() || animate);
        for (n, to) in [("w", f.w), ("h", f.h), ("r", f.r), ("top", f.top)] {
            if moved && !animate { jump(&g.comp, &self.p, n, to)? } else { spring(&g.comp, &self.p, n, to, t.springs.notch, animate)? }
        }
        Ok(())
    }
    /// Puts its middle at `x` pixels from the left end of the edge. Under the pointer that moves it, it is there at once.
    pub fn slide(&self, g: &Gfx, t: &Theme, x: f32, at_once: bool) -> Result<()> {
        let was = self.x.replace(Some(x));
        if was == Some(x) { return Ok(()) }
        let animate = t.animate && !at_once && was.is_some();
        if self.slid.replace(self.slid.get() || animate) && !animate { jump(&g.comp, &self.p, "x", x) } else { spring(&g.comp, &self.p, "x", x, t.springs.notch, animate) }
    }
}

pub const CLOSED_ROUND: f32 = 13.;

/// The piece between the edge of the screen and the side of the notch, whose lower edge is a quarter of a circle.
fn flare(n: u32, right: bool, colour: [f32; 4]) -> Vec<u8> {
    let r = n as f32;
    (0..n * n).flat_map(|i| {
        let (x, y) = ((i % n) as f32 + 0.5, (i / n) as f32 + 0.5);
        let x = if right { r - x } else { x };
        // The circle's middle is the corner furthest from both.
        let a = cover(r - (x * x + (r - y) * (r - y)).sqrt());
        [colour[2], colour[1], colour[0], 1.].map(|c| (c * a * 255.).round() as u8)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_flare_joins_the_edge_and_the_side() {
        for right in [false, true] {
            let n = 12;
            let px = flare(n, right, [0., 0., 0., 1.]);
            let alpha = |x: u32, y: u32| px[((y * n + if right { n - 1 - x } else { x }) * 4 + 3) as usize];
            assert_eq!(alpha(n - 1, 0), 255, "full in the corner of the notch and the edge");
            assert_eq!(alpha(0, n - 1), 0, "empty in the opposite one");
            assert!((1..n).all(|i| alpha(i, 0) >= alpha(i - 1, 0) && alpha(n - 1, i) <= alpha(n - 1, i - 1)));
        }
    }
}
