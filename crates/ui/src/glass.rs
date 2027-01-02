use crate::look::Mix;
use crate::motion::{follow, v2, v3};
use crate::theme::Theme;
use platform::comp::*;
use platform::gfx::Gfx;
use platform::{Interface, Result};
use shell_core::pixels::{cover, outside, soften};

/// Room a window needs around a panel for its shadow, at 100% scaling.
pub const ROOM: f32 = 32.;
/// The same for the flat shadow of a [`Glass::low`] panel.
pub const LOW: f32 = 6.;

/// How far down, how far out, how much smaller than the panel, and how strong.
type Cast = [f32; 4];
const HIGH_CASTS: [Cast; 2] = [[0.5, 1.5, 0., 0.18], [4., 10., 1., 0.42]];
const LOW_CASTS: [Cast; 2] = [[0.5, 1.5, 0., 0.35], [2., 4., 0.5, 0.6]];

/// A rounded panel: the desktop shining through, a thin border and a soft shadow that falls downwards.
/// Its parts follow the size of `root`, which may itself be animated.
pub struct Glass { pub root: ContainerVisual }

impl Glass {
    pub fn new(g: &Gfx, t: &Theme, radius: f32, scale: f32) -> Result<Self> { Self::build(g, t, radius, scale, ROOM, &HIGH_CASTS) }
    /// For pieces that lie close to the desktop, such as the bar.
    pub fn low(g: &Gfx, t: &Theme, radius: f32, scale: f32) -> Result<Self> { Self::build(g, t, radius, scale, LOW, &LOW_CASTS) }

    fn build(g: &Gfx, t: &Theme, radius: f32, scale: f32, room: f32, casts: &[Cast]) -> Result<Self> {
        let c = &g.comp;
        let root = c.CreateContainerVisual()?;
        let me: CompositionObject = root.cast()?;

        let (nine, m) = frame_brush(g, t, radius, scale, room, casts)?;
        let around = c.CreateSpriteVisual()?;
        around.SetBrush(&nine)?;
        around.SetOffset(v3(-m, -m))?;
        follow(c, &around, "Size", "Vector2(v.Size.X + 2 * m, v.Size.Y + 2 * m)", &[("v", &me)], &[("m", m)])?;

        let body = c.CreateContainerVisual()?;
        body.SetRelativeSizeAdjustment(v2(1., 1.))?;
        body.SetClip(&rounded(c, &me, radius)?)?;
        fill(g, t, &body, &t.mix)?;
        root.Children()?.InsertAtTop(&body)?;
        root.Children()?.InsertAtTop(&around)?;
        Ok(Self { root })
    }
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32) -> Result<()> {
        self.root.SetOffset(v3(x, y))?;
        self.root.SetSize(v2(w, h))
    }
}

/// The high shadow and the border of a panel for something that isn't glass, and how far the picture reaches past it.
pub fn around(g: &Gfx, t: &Theme, radius: f32, scale: f32) -> Result<(CompositionNineGridBrush, f32)> { frame_brush(g, t, radius, scale, ROOM, &HIGH_CASTS) }

/// The same with the flat shadow of a [`Glass::low`] panel.
pub fn around_low(g: &Gfx, t: &Theme, radius: f32, scale: f32) -> Result<(CompositionNineGridBrush, f32)> { frame_brush(g, t, radius, scale, LOW, &LOW_CASTS) }

/// Shadow and border: one small picture whose middle is stretched, and which is empty there.
fn frame_brush(g: &Gfx, t: &Theme, radius: f32, scale: f32, room: f32, casts: &[Cast]) -> Result<(CompositionNineGridBrush, f32)> {
    let m = (room * scale).ceil();
    let inset = m + (radius + if room > LOW { 6. * scale } else { 0. }).ceil();
    let side = (inset * 2.) as u32 + 4;
    let img = g.image(side, &frame(side, m, radius, scale, t, casts))?;
    img.SetStretch(CompositionStretch::Fill)?;
    let nine = g.comp.CreateNineGridBrush()?;
    nine.SetSource(&img)?;
    nine.SetInsets(inset)?;
    nine.SetIsCenterHollow(true)?;
    Ok((nine, m))
}

/// Cuts off everything outside a rounded rectangle as large as `of`, also while that changes size.
/// Uses `RectangleClip` on Windows 11 and falls back to `CompositionRoundedRectangleGeometry` +
/// `CompositionGeometricClip` on Windows 10 (where `ICompositor7::CreateRectangleClip` returns `E_NOINTERFACE`).
pub fn rounded(c: &Compositor, of: &CompositionObject, radius: f32) -> Result<CompositionClip> {
    if let Ok(clip) = c.CreateRectangleClip() {
        let r = v2(radius, radius);
        clip.SetTopLeftRadius(r)?;
        clip.SetTopRightRadius(r)?;
        clip.SetBottomLeftRadius(r)?;
        clip.SetBottomRightRadius(r)?;
        follow(c, &clip, "Right", "v.Size.X", &[("v", of)], &[])?;
        follow(c, &clip, "Bottom", "v.Size.Y", &[("v", of)], &[])?;
        return clip.cast();
    }
    let geom = c.CreateRoundedRectangleGeometry()?;
    geom.SetCornerRadius(v2(radius, radius))?;
    follow(c, &geom, "Size", "v.Size", &[("v", of)], &[])?;
    let clip = c.CreateGeometricClipWithGeometry(&geom)?;
    clip.cast()
}

/// Covers everything behind: blurred and tinted, or in one colour when transparency is off.
pub fn backdrop(g: &Gfx, t: &Theme) -> Result<ContainerVisual> {
    let v = g.comp.CreateContainerVisual()?;
    v.SetRelativeSizeAdjustment(v2(1., 1.))?;
    fill(g, t, &v, &t.veil)?;
    Ok(v)
}

fn fill(g: &Gfx, t: &Theme, on: &ContainerVisual, mix: &Mix) -> Result<()> {
    let layer = |brush: &CompositionBrush| -> Result<()> {
        let s = g.comp.CreateSpriteVisual()?;
        s.SetRelativeSizeAdjustment(v2(1., 1.))?;
        s.SetBrush(brush)?;
        on.Children()?.InsertAtTop(&s)
    };
    if !t.glass { return layer(&g.solid(t.solid)?.cast()?) }
    if let Ok(b) = g.backdrop(&mix.matrix()) { return layer(&b) }
    // Without the effect, a plain colour over the backdrop comes closest (or solid if host backdrop is unavailable).
    if let Ok(host) = g.comp.CreateHostBackdropBrush() {
        layer(&host.cast()?)?;
        return layer(&g.solid(mix.tint())?.cast()?);
    }
    layer(&g.solid(t.solid)?.cast()?)
}

/// Premultiplied BGRA pixels of the shadow and the border, empty where the panel is.
fn frame(side: u32, m: f32, radius: f32, s: f32, t: &Theme, casts: &[Cast]) -> Vec<u8> {
    let (n, wide) = (side as usize, side as f32);
    let mut shadow = vec![0f32; n * n];
    if t.shadow[3] > 0. {
        for [down, out, less, strength] in casts.iter().map(|c| [c[0] * s, c[1] * s, c[2] * s, c[3]]) {
            let mut one: Vec<f32> = (0..n * n).map(|i| cover(outside((i % n) as f32 + 0.5, (i / n) as f32 + 0.5 - down, wide, m + less, radius).0)).collect();
            soften(&mut one, n, out);
            for (all, a) in shadow.iter_mut().zip(one) { *all += (1. - *all) * a * strength * t.shadow[3] }
        }
    }
    let line = s.floor().max(1.);
    let mut px = Vec::with_capacity(n * n * 4);
    for (i, dark) in shadow.into_iter().enumerate() {
        let (d, up) = outside((i % n) as f32 + 0.5, (i / n) as f32 + 0.5, wide, m, radius);
        let border = cover(d) - cover(d + line);
        let e: Vec<f32> = t.edge.iter().zip(t.shine).map(|(a, b)| a + (b - a) * up * up).collect();
        let (dark, light) = (dark * (1. - cover(d)), border * e[3]);
        px.extend([2, 1, 0].map(|c| ((t.shadow[c] * dark + e[c] * light) * 255.).round() as u8));
        px.push(((dark + light) * 255.).round() as u8);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::settings::Settings;

    #[test]
    fn the_shadow_falls_downwards_and_fits_its_room() {
        let sys = platform::theme::System { dark: false, accent: [0; 3], transparency: true, animations: true, energy_saver: false, contrast: None, wall: None };
        let t = Theme::new(&sys, &Settings::default());
        for (room, casts, s) in [(ROOM, &HIGH_CASTS, 1.), (ROOM, &HIGH_CASTS, 1.5), (LOW, &LOW_CASTS, 1.25)] {
            let m = (room * s).ceil();
            let side = (m * 2. + 80. * s) as u32;
            let px = frame(side, m, 14. * s, s, &t, casts);
            let alpha = |x: u32, y: u32| px[((y * side + x) * 4 + 3) as usize];
            let mid = side / 2;
            assert_eq!(alpha(mid, mid), 0, "the middle must be empty");
            assert!(alpha(mid, side - m as u32) > alpha(mid, m as u32 - 1) + 10, "below should be darker than above");
            for i in 0..side { for a in [alpha(i, 0), alpha(i, side - 1), alpha(0, i), alpha(side - 1, i)] { assert!(a <= 3, "cut off at {i}: {a}") } }
            assert!(px.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "colours must not be stronger than their alpha");
        }
    }
}
