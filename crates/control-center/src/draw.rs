//! How each thing on a panel looks.
use crate::content::{End, HANDLE, Item, Kind, Look, NUMBER, Pic};
use platform::comp::CompositionBrush;
use platform::gfx::{Align, Canvas, Font, Gfx};
use platform::access::State;
use platform::{Interface, Result};
use shell_core::edit::Line;
use ui::{Theme, paint::{cover, faint, outline, slider, soft}, player::{self, toned}};

/// Between the edge of a text field and its text.
pub const INSET: f32 = 12.;
/// How far long text in a field moves to the left, so its cursor can be seen.
pub fn shift(g: &Gfx, t: &Theme, l: &Line, wide: f32, s: f32) -> f32 { (g.text_at(l.text(), Font::Text, t.size.body * s, l.cursor()) - (wide - 2. * INSET) * s).max(0.) }

pub fn item(g: &Gfx, theme: &Theme, i: &Item, s: f32) -> Result<CompositionBrush> {
    let own = toned(theme, i.tone);
    let t = own.as_ref().unwrap_or(theme);
    // One colour needs no picture of its own.
    if i.look == Look::Player(player::Look::Paper) { return g.solid(if own.is_some() { t.solid } else { [0.; 4] })?.cast() }
    let [w, h] = [i.area[2], i.area[3]].map(|n| (n * s).round());
    g.draw(w, h, |c| paint(g, t, i, s, c))?.cast()
}

/// `t` already has the colours of the item.
fn paint(g: &Gfx, t: &Theme, i: &Item, s: f32, c: &Canvas) -> Result<()> {
    let [w, h] = [i.area[2], i.area[3]].map(|n| (n * s).round());
    let all = [0., 0., w, h];
    let (ink, ink2) = if i.disabled { (faint(t.text, 0.4), faint(t.text2, 0.5)) } else { (t.text, t.text2) };
    let line = |c: &Canvas, text: &str, font: Font, px: f32, [x, y, wide, high]: [f32; 4], ink| c.text(text, font, px * s, [x * s, y * s, wide * s, high * s], Align::Left, ink);
    let (wide, high) = (i.area[2], i.area[3]);
    // Two lines, or one in the middle.
    let lines = |c: &Canvas, x: f32, wide: f32, a: &str, b: &str| {
        if b.is_empty() { return line(c, a, Font::Bold, t.size.body, [x, 0., wide, high], ink) }
        line(c, a, Font::Bold, t.size.body, [x, high / 2. - 18., wide, 18.], ink)?;
        line(c, b, Font::Text, t.size.small, [x, high / 2. + 0.5, wide, 17.], ink2)
    };
    let icon = |c: &Canvas, what: &str, px: f32, area: [f32; 4], ink| c.text(what, Font::Icon, px * s, area, Align::Center, ink);
    match &i.look {
        Look::Card => {
            soft(c, t, all, t.radius.card * s, t.card, s)?;
            // White on nearly white needs an edge.
            if t.contrast || t.dark { Ok(()) } else { outline(c, all, t.radius.card * s, s.round().max(1.), faint(t.line, 0.6)) }
        }
        Look::Pill { on, split } => {
            let r = h / 2.;
            if *on {
                c.fill(all, r, if i.disabled { faint(t.accent, 0.4) } else { t.accent })?;
            } else {
                soft(c, t, all, r, t.fill, s)?;
                if !t.contrast {
                    outline(c, all, r, s.round().max(1.), faint(t.line, 0.5))?;
                }
            }
            if *split {
                let div_x = (w - 28. * s).round();
                let div_col = if *on { faint(t.on_accent, 0.25) } else { faint(t.line, 0.6) };
                c.fill([div_x, 8. * s, s.round().max(1.), h - 16. * s], 0., div_col)?;
            }
            Ok(())
        }
        Look::Title(text, px) => line(c, text, Font::Title, *px, [0., 0., wide, high], ink),
        Look::Heading(text) => line(c, text, Font::Bold, t.size.small, [0., 0., wide, high], ink2),
        Look::Strong(text) => line(c, text, Font::Bold, t.size.list, [0., 0., wide, high], ink),
        Look::Text(text) => if high > 51. { c.paragraph(text, Font::Text, t.size.small * s, all, ink2) } else { line(c, text, Font::Text, t.size.body, [0., 0., wide, high], ink2) },
        Look::Tile { icon: what, name, detail, on } => {
            let (fg, fg2) = if *on {
                (if i.disabled { faint(t.on_accent, 0.5) } else { t.on_accent }, faint(t.on_accent, 0.82))
            } else {
                (ink, ink2)
            };
            let ia = [(10. * s).round(), 0., (22. * s).round(), h];
            icon(c, what, 14., ia, fg)?;
            if detail.is_empty() {
                line(c, name, Font::Text, t.size.body, [36., 0., wide - 42., high], fg)
            } else {
                line(c, name, Font::Text, t.size.body, [36., high / 2. - 15., wide - 42., 15.], fg)?;
                line(c, detail, Font::Text, t.size.small, [36., high / 2. + 0.5, wide - 42., 14.], fg2)
            }
        }
        Look::Icon(what) => {
            let on_pill = matches!(i.state, State::On(true));
            let col = if on_pill { t.on_accent } else if wide < 31. { ink2 } else { ink };
            icon(c, what, if *what == "\u{E711}" || *what == "\u{E76C}" && wide < 30. { 10. } else { 16. }, all, col)
        }
        Look::Cover(p) => cover(c, t, p, all, t.radius.small * s, s),
        Look::Round(what) => { c.fill(all, h / 2., ink)?; icon(c, what, 16., all, t.solid) }
        Look::Player(look) => player::paint(g, t, look, i.disabled, (w, h), s, c),
        Look::Slider(v, kind) => {
            let end = if *kind == Kind::Number { NUMBER } else { 0. };
            let (thick, d, col) = if *kind == Kind::Small { (3.5, 10., t.accent) } else { (5., 14., t.accent) };
            slider(c, t, [HANDLE * s, 0., w - (2. * HANDLE + end) * s, h], *v as f32 / 100., (thick, d), col, s)?;
            if end > 0. { c.text(&v.to_string(), Font::Bold, t.size.body * s, [w - end * s, 0., end * s, h], Align::Right, ink)? }
            Ok(())
        }
        Look::Track { title, artist } => lines(c, 4., wide - 8., title, artist),
        Look::Link { icon: what, text } => {
            let (px, gap) = (t.size.small * s, if what.is_empty() { 0. } else { 22. * s });
            let long = g.text_width(text, Font::Text, px);
            // At the right end of a line, or in the middle of its own.
            let from = if wide > 200. { (w - long - gap) / 2. } else { w - long - gap - 8. * s }.max(0.).round();
            if !what.is_empty() { icon(c, what, 14., [from, 0., 16. * s, h], ink2)? }
            c.text(text, Font::Text, px, [from + gap, 0., long + 1., h], Align::Left, ink2)
        }
        Look::Big(text) => {
            c.text("Volume", Font::Text, t.size.body * s, [0., 8. * s, w / 2., h - 8. * s], Align::Left, ink2)?;
            c.text(text, Font::Title, 30. * s, all, Align::Right, ink)
        }
        Look::Row { pic, name, detail, aside, end, line: above } => {
            if *above { c.fill([44. * s, 0., w - 58. * s, s.round().max(1.)], 0., t.line)? }
            let room = [12. * s, 0., 24. * s, h];
            let from = match pic {
                Pic::Glyph(what) => { icon(c, what, 16., room, ink)?; 46. }
                Pic::Strong(what) => { icon(c, what, 16., room, t.accent)?; 46. }
                Pic::App(p) => { let d = (28. * s).round(); if let Some(p) = p { c.picture(&p.pixels, p.size, [(11. * s).round(), ((h - d) / 2.).round(), d, d], 0.)? } else { soft(c, t, [11. * s, (h - d) / 2., d, d], t.radius.small * s, t.fill, s)? } 50. }
            };
            let used = match end { End::Nothing => 14., End::Arrow => 32., End::Check => 46., End::Lock => 40. } + if aside.is_empty() { 0. } else { 44. };
            lines(c, from, wide - from - used, name, detail)?;
            if !aside.is_empty() { c.text(aside, Font::Text, t.size.small * s, [w - 60. * s, 0., 46. * s, h], Align::Right, ink2)? }
            match end {
                End::Nothing => Ok(()),
                End::Lock => icon(c, "\u{E72E}", 12., [w - 35. * s, 0., 20. * s, h], ink2),
                End::Arrow => icon(c, "\u{E76C}", 10., [w - 32. * s, 0., 20. * s, h], ink2),
                End::Check => { let d = 22. * s; let a = [w - 36. * s, (h - d) / 2., d, d]; c.fill(a, d / 2., t.accent)?; icon(c, "\u{E73E}", 11., a, t.on_accent) }
            }
        }
        Look::Switch { name, on } => {
            line(c, name, Font::Bold, t.size.body, [18., 0., wide - 90., high], ink)?;
            let (pw, ph) = (42. * s, 22. * s);
            let (x, y) = (w - pw - 16. * s, (h - ph) / 2.);
            if *on { c.fill([x, y, pw, ph], ph / 2., if i.disabled { faint(t.accent, 0.4) } else { t.accent })? } else { outline(c, [x, y, pw, ph], ph / 2., 1.5 * s, ink2)? }
            let d = 14. * s;
            c.fill([if *on { x + pw - d - 4. * s } else { x + 4. * s }, y + 4. * s, d, d], d / 2., if *on { t.on_accent } else { ink2 })
        }
        Look::Month { names, weeks, today } => {
            let (one, row) = (w / 7., 34. * s);
            for (n, name) in names.iter().enumerate() { c.text(name, Font::Text, t.size.small * s, [n as f32 * one, 0., one, 24. * s], Align::Center, ink2)? }
            for (n, day) in weeks.iter().enumerate().filter_map(|(n, d)| d.map(|d| (n, d))) {
                let a = [(n % 7) as f32 * one, 24. * s + (n / 7) as f32 * row, one, row];
                let now = *today == Some(day);
                if now { let d = 30. * s; c.fill([a[0] + (one - d) / 2., a[1] + (row - d) / 2., d, d], d / 2., t.accent)? }
                c.text(&day.to_string(), if now { Font::Bold } else { Font::Text }, t.size.body * s, a, Align::Center, if now { t.on_accent } else { ink })?;
            }
            Ok(())
        }
        Look::Note { icon: p, title, text, when } => {
            let d = (32. * s).round();
            if let Some(p) = p { c.picture(&p.pixels, p.size, [(13. * s).round(), (11. * s).round(), d, d], t.radius.small * s)? } else { soft(c, t, [13. * s, 11. * s, d, d], t.radius.small * s, t.fill, s)?; icon(c, "\u{E7E7}", 14., [13. * s, 11. * s, d, d], ink2)? }
            line(c, title, Font::Bold, t.size.body, [58., 9., wide - 58. - 56., 18.], ink)?;
            c.text(when, Font::Text, t.size.small * s, [w - 54. * s, 9. * s, 50. * s, 18. * s], Align::Right, ink2)?;
            c.paragraph(text, Font::Text, t.size.small * s, [58. * s, 27. * s, w - 62. * s, 34. * s], ink2)
        }
        Look::Digits(code) => {
            let (n, one, gap) = (code.len(), 33_f32, 5_f32);
            let each = (one + gap).min((wide - 8.) / n as f32);
            for (k, digit) in code.chars().enumerate() {
                // Halves are easier to read.
                let x = k as f32 * each + if n % 2 == 0 && k >= n / 2 { 7. } else { 0. };
                let a = [x * s, 0., (each - gap) * s, h];
                soft(c, t, a, (each - gap) / 2. * s, t.fill, s)?;
                c.text(&digit.to_string(), Font::Title, 20. * s, a, Align::Center, ink)?;
            }
            Ok(())
        }
        Look::Button(text, main) => {
            let strong = *main && !i.disabled;
            if strong { c.fill(all, h / 2., t.accent)? } else { soft(c, t, all, h / 2., t.fill, s)? }
            c.text(text, Font::Bold, t.size.body * s, all, Align::Center, if strong { t.on_accent } else { ink })
        }
        Look::Press(text) => {
            soft(c, t, all, h / 2., t.fill, s)?;
            c.text(text, Font::Bold, t.size.small * s, [10. * s, 0., w - 20. * s, h], Align::Center, ink)
        }
        Look::Field { line: l, hint, typing, .. } => {
            outline(c, all, h / 2., if *typing { 2. } else { 1. } * s, if *typing { t.accent } else { ink2 })?;
            let (px, inner) = (t.size.body * s, w - 2. * INSET * s);
            let left = INSET * s - shift(g, t, l, wide, s);
            let along = |byte| left + g.text_at(l.text(), Font::Text, px, byte);
            c.within([INSET * s - 1., 0., inner + 3. * s, h], |c| {
                let (from, to) = l.selection();
                if from != to && *typing { c.fill([along(from), 7. * s, along(to) - along(from), h - 14. * s], 3. * s, faint(t.accent, 0.45))? }
                if l.is_empty() { c.text(hint, Font::Text, px, [INSET * s, 0., inner, h], Align::Left, ink2)? } else { c.text(l.text(), Font::Text, px, [left, 0., 100_000., h], Align::Left, ink)? }
                // It doesn't blink, because each blink would mean drawing it all again.
                if *typing { c.fill([along(l.cursor()).round(), 9. * s, (1.5 * s).max(1.).round(), h - 18. * s], 0., ink)? }
                Ok(())
            })
        }
        Look::Bar => c.fill(all, w / 2., t.press),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform::status::Cover;
    use platform::theme::System;
    use shell_core::settings::Settings;

    /// Draws every panel into `target/pictures`, without a window: cargo test -p control-center pictures -- --ignored
    #[test]
    #[ignore = "makes pictures to look at"]
    fn pictures() {
        use crate::content::{Part, View, tests::{VIEWS, around, laptop, notes, show}};
        use shell_core::nearby::{Problem, Question};
        let _session = platform::window::start().unwrap().expect("another copy is running");
        let (g, s) = (Gfx::new().unwrap(), 1.5);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&dir).unwrap();
        // Something like a cover: a warm sky over water.
        let n = 352;
        let art: Vec<u8> = (0..n * n).flat_map(|i| { let (x, y) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32); let sun = (((x - 0.55).powi(2) + (y - 0.42).powi(2)).sqrt() < 0.2) as u8 as f32; let sea = (y > 0.62) as u8 as f32; [40. + 60. * sea, 70. + 110. * sun * (1. - sea), 214. + 40. * sun - 90. * sea, 255.].map(|v: f32| v as u8) }).collect();
        let cover = std::sync::Arc::new(Cover { size: (n, n), pixels: art });
        for dark in [true, false] {
            let sys = System { dark, accent: [0, 120, 212], transparency: false, animations: true, energy_saver: false, contrast: None, wall: None };
            let t = Theme::new(&sys, &Settings::default());
            for (view, without) in VIEWS.map(|v| (v, false)).into_iter().chain([(View::Panel, true)]) {
                let mut st = laptop();
                if without { st.network = platform::status::Network::Wifi { bars: 3, internet: false }; st.devices.truncate(1); }
                if let Some(m) = &mut st.media { m.cover = Some(cover.clone()) }
                let ns = notes(3);
                // Some have a second picture: before the user allowed notifications, with a password, and with a question.
                for (name, ns) in [("", &ns), ("-ask", if view == View::Today { &platform::notes::Notes::Off } else { &ns })].into_iter().take(if matches!(view, View::Tiles | View::Sound | View::Music) || without { 1 } else { 2 }) {
                    let mut list = around(view);
                    if let Some(l) = list.as_mut().filter(|_| !name.is_empty()) {
                        if view == View::Networks { l.press(Part::Row(3)); l.line.insert("low tide at nine") }
                        else { let mut a = l.around.clone(); a.question = Some(("Keyboard".into(), Question::Same("482913".into()))); a.problem = Some(("Speaker".into(), Problem::Connect)); l.update(a); }
                    }
                    // In the second picture of the notifications, one is being answered. In that of the panel, the tiles are scrolled.
                    let mut line = Line::default();
                    line.insert("See you there");
                    let answer = crate::content::Answer { id: 0, line: Some(line), sent: crate::content::Sent::Writing };
                    let second = !name.is_empty();
                    let (items, w, h) = show(view, &st, ns, None, |f| crate::content::Facts { dark, list: list.as_ref(), typing: true, answer: second.then_some(&answer), top: if second { 2 } else { 0 }, ..*f }.layout());
                    let (w, h) = ((w * s) as u32, (h * s) as u32);
                    let px = g.pixels(w, h, |c| {
                        c.fill([0., 0., w as f32, h as f32], 0., t.solid)?;
                        for i in &items {
                            let own = toned(&t, i.tone);
                            let t = own.as_ref().unwrap_or(&t);
                            let [x, y, iw, ih] = i.area.map(|n| (n * s).round());
                            if i.look == Look::Player(player::Look::Paper) { if own.is_some() { c.fill([x, y, iw, ih], 0., t.solid)? } continue }
                            c.at([x, y], |c| paint(&g, t, i, s, c))?;
                        }
                        Ok(())
                    }).unwrap();
                    // The simplest file that everything can open.
                    let mut f = b"BM".to_vec();
                    for v in [54 + px.len() as u32, 0, 54, 40, w, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] { f.extend(v.to_le_bytes()) }
                    f.extend(px);
                    std::fs::write(dir.join(format!("{view:?}{name}{}-{}.bmp", if without { "-without" } else { "" }, if dark { "dark" } else { "light" })), f).unwrap();
                }
            }
        }
    }
}
