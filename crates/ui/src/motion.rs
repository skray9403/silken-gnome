//! Animations run in the Windows compositor, so they cost our process nothing.
use crate::Theme;
use crate::look::Spring;
use platform::comp::*;
use platform::{HSTRING, Interface, Result, Vector2, Vector3, h};
use platform::foundation::{IReference, PropertyValue, TimeSpan};

pub fn ms(n: u32) -> TimeSpan { TimeSpan { Duration: n as i64 * 10_000 } }
pub fn v2(x: f32, y: f32) -> Vector2 { Vector2 { X: x, Y: y } }
pub fn v3(x: f32, y: f32) -> Vector3 { Vector3 { X: x, Y: y, Z: 0. } }

/// Keeps `target` equal to a formula of other animated values.
pub fn follow(c: &Compositor, on: &impl Interface, target: &str, formula: &str, objects: &[(&str, &CompositionObject)], numbers: &[(&str, f32)]) -> Result<()> {
    let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(formula))?;
    for (n, o) in objects { e.SetReferenceParameter(&HSTRING::from(*n), *o)? }
    for (n, v) in numbers { e.SetScalarParameter(&HSTRING::from(*n), *v)? }
    on.cast::<CompositionObject>()?.StartAnimation(&HSTRING::from(target), &e)
}

/// Moves a number to `to` with a spring, or at once when animations are off.
pub fn spring(c: &Compositor, p: &CompositionPropertySet, name: &str, to: f32, s: Spring, animate: bool) -> Result<()> {
    let n = HSTRING::from(name);
    if !animate { p.StopAnimation(&n)?; return p.InsertScalar(&n, to) }
    let a = c.CreateSpringScalarAnimation()?;
    a.SetFinalValue(&PropertyValue::CreateSingle(to)?.cast::<IReference<f32>>()?)?;
    a.SetDampingRatio(s.damping)?;
    a.SetPeriod(ms(s.period))?;
    p.StartAnimation(&n, &a)
}
/// Puts a number somewhere at once while it may still be moving. A value that is simply set then gets lost, and
/// what follows the number stays where the animation was. Another animation does take over.
pub fn jump(c: &Compositor, p: &CompositionPropertySet, name: &str, to: f32) -> Result<()> {
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(1., to)?;
    a.SetDuration(ms(1))?;
    p.StartAnimation(&HSTRING::from(name), &a)
}
/// How a number gets from one key to the next: as something thrown up does, as it falls, or softly at both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease { Rise, Fall, Soft }
impl Ease {
    /// The two points of its curve.
    pub fn curve(self) -> [(f32, f32); 2] { match self { Self::Rise => [(0.2, 0.), (0., 1.)], Self::Fall => [(0.4, 0.), (1., 1.)], Self::Soft => [(0.4, 0.), (0.2, 1.)] } }
    pub fn of(self, c: &Compositor) -> Result<CubicBezierEasingFunction> { let [a, b] = self.curve(); c.CreateCubicBezierEasingFunction(v2(a.0, a.1), v2(b.0, b.1)) }
}
/// Moves a number through some keys, each when, as a part of the time, what, and how. It starts from where it is, unless
/// the first key is at 0. It always ends after so many `times`.
pub fn keys(c: &Compositor, p: &CompositionPropertySet, name: &str, all: &[(f32, f32, Ease)], time: u32, times: i32) -> Result<()> {
    let a = c.CreateScalarKeyFrameAnimation()?;
    for (at, to, how) in all { a.InsertKeyFrameWithEasingFunction(*at, *to, &how.of(c)?)? }
    a.SetDuration(ms(time))?;
    a.SetIterationBehavior(AnimationIterationBehavior::Count)?;
    a.SetIterationCount(times.max(1))?;
    p.StartAnimation(&HSTRING::from(name), &a)
}
/// Lets a visual settle at its full size, starting from `from`. Its own property `s` holds how large it is.
pub fn settle(c: &Compositor, v: &Visual, from: f32, s: Spring) -> Result<()> {
    let p = v.Properties()?;
    p.InsertScalar(h!("s"), from)?;
    follow(c, v, "Scale", "Vector3(p.s, p.s, 1)", &[("p", &p.cast()?)], &[])?;
    spring(c, &p, "s", 1., s, true)
}

pub fn fade(c: &Compositor, v: &Visual, to: f32, time: u32) -> Result<()> { fade_later(c, v, to, time, 0) }
/// Waits before it fades.
pub fn fade_later(c: &Compositor, v: &Visual, to: f32, time: u32, wait: u32) -> Result<()> {
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(1., to)?;
    a.SetDuration(ms(time))?;
    if wait > 0 { a.SetDelayTime(ms(wait))? }
    v.StartAnimation(&HSTRING::from("Opacity"), &a)
}

/// Slows down towards the end.
fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> { c.CreateCubicBezierEasingFunction(v2(0.2, 0.8), v2(0.2, 1.)) }

/// Fades in while growing from 92% away from the point `(x, y)`, for panels that can't use [`crate::Sheet`].
pub fn appear(c: &Compositor, v: &Visual, (x, y): (f32, f32), t: &Theme) -> Result<()> {
    if !t.animate { v.StopAnimation(h!("Scale"))?; v.SetScale(Vector3 { X: 1., Y: 1., Z: 1. })?; return v.SetOpacity(1.) }
    v.SetCenterPoint(v3(x, y))?;
    v.SetOpacity(0.)?;
    fade(c, v, 1., t.time.open * 2 / 3)?;
    settle(c, v, 0.92, t.springs.panel)
}

/// Changes a visual's size from whatever it is now, also in the middle of an earlier change.
pub fn resize(c: &Compositor, v: &Visual, w: f32, h: f32, time: u32, animate: bool) -> Result<()> {
    if !animate { v.StopAnimation(&HSTRING::from("Size"))?; return v.SetSize(v2(w, h)) }
    let a = c.CreateVector2KeyFrameAnimation()?;
    a.InsertKeyFrameWithEasingFunction(1., v2(w, h), &ease(c)?)?;
    a.SetDuration(ms(time))?;
    v.StartAnimation(&HSTRING::from("Size"), &a)
}

/// How often a text cursor blinks before it stays put, about five seconds as in Windows.
const BLINKS: i32 = 5;

/// A text cursor's blink. Calling it again starts from the visible half.
/// While anything moves, Windows draws the whole screen 60 times a second, so never let this run unseen or without an end.
pub fn blink(c: &Compositor, v: &Visual, on: bool) -> Result<()> {
    let name = HSTRING::from("Opacity");
    v.StopAnimation(&name)?;
    v.SetOpacity(1.)?;
    if !on { return Ok(()) }
    let a = c.CreateScalarKeyFrameAnimation()?;
    let step = c.CreateStepEasingFunction()?;
    for (at, to) in [(0., 1.), (0.5, 0.), (1., 1.)] { a.InsertKeyFrameWithEasingFunction(at, to, &step)? }
    a.SetDuration(ms(1060))?;
    a.SetIterationBehavior(AnimationIterationBehavior::Count)?;
    a.SetIterationCount(BLINKS)?;
    v.StartAnimation(&name, &a)
}

pub fn slide(c: &Compositor, v: &Visual, to: Vector3, time: u32, animate: bool) -> Result<()> {
    if !animate { v.StopAnimation(&HSTRING::from("Offset"))?; return v.SetOffset(to) }
    let a = c.CreateVector3KeyFrameAnimation()?;
    a.InsertKeyFrameWithEasingFunction(1., to, &ease(c)?)?;
    a.SetDuration(ms(time))?;
    v.StartAnimation(&HSTRING::from("Offset"), &a)
}
