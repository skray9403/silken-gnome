//! What the bar says, separate from how it is drawn.
use platform::gfx::{Font, Gfx};
use platform::notes::Notes;
use platform::status::{Cover, Network, Status};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side { Left, Middle, Notes, Status, Clock }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part { Activities, Menu, Name, Playing, Play, Notes, Network, Volume, Battery, Clock }

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub part: Part,
    pub cover: Option<Arc<Cover>>,
    /// Icons that lie over each other a little, for the apps with notifications.
    pub faces: Vec<Option<Arc<Cover>>>,
    /// Before the text.
    pub icon: &'static str,
    pub text: String,
    /// More text, in the other style: the artist, or the time after the date.
    pub aside: String,
    pub label: String,
}

impl Content {
    pub const PAD: f32 = 7.;
    pub const BETWEEN: f32 = 6.;
    fn new(part: Part, icon: &'static str, text: &str, label: String) -> Self { Self { part, cover: None, faces: vec![], icon, text: text.into(), aside: String::new(), label } }
    pub fn fonts(&self) -> (Font, Font) { (if matches!(self.part, Part::Name | Part::Playing | Part::Notes) { Font::Bold } else { Font::Text }, if self.part == Part::Clock { Font::Bold } else { Font::Text }) }
    /// Widths of both texts, in pixels. A long title leaves some room for the artist.
    pub fn texts(&self, g: &Gfx, px: f32, s: f32) -> (f32, f32) {
        let (a, b) = self.fonts();
        let of = |t: &str, f| if t.is_empty() { 0. } else { g.text_width(t, f, px) + 1. };
        let (a, b) = (of(&self.text, a), of(&self.aside, b));
        let most = 280. * s;
        let first = a.min(most - b.min(90. * s));
        (first, b.min(most - first))
    }
    pub fn width(&self, g: &Gfx, px: f32, s: f32) -> f32 {
        let (a, b) = self.texts(g, px, s);
        let text = a + if b > 0. { b + Self::BETWEEN * s } else { 0. };
        let cover = if self.cover.is_some() { super::COVER + 8. - Self::PAD } else { 0. };
        let icon = if self.part == Part::Activities { 26. } else if self.part == Part::Menu { 17. } else if self.icon.is_empty() { 0. } else { super::ICON + 2. + if self.text.is_empty() { 0. } else { 6. } };
        let faces = if self.faces.is_empty() { 0. } else { super::FACE + super::OVER * (self.faces.len() - 1) as f32 + 6. };
        (text + (icon + cover + faces + 2. * Self::PAD) * s).ceil()
    }
}

const BATTERY: [&str; 11] = ["\u{E850}", "\u{E851}", "\u{E852}", "\u{E853}", "\u{E854}", "\u{E855}", "\u{E856}", "\u{E857}", "\u{E858}", "\u{E859}", "\u{E83F}"];
/// A globe with a line through it.
const GLOBE: &str = "\u{F384}";
const CHARGING: [&str; 11] = ["\u{E85A}", "\u{E85B}", "\u{E85C}", "\u{E85D}", "\u{E85E}", "\u{E85F}", "\u{E860}", "\u{E861}", "\u{E862}", "\u{E83E}", "\u{EA93}"];

pub fn groups(app: &str, s: &Status, clock: &str, playing: bool, notes: &Notes) -> Vec<(Side, Vec<Content>)> {
    let left = vec![Content::new(Part::Activities, "", "", "Activities".into()), Content::new(Part::Menu, "", "", "Main menu".into()), Content::new(Part::Name, "", app, app.into())];
    let mut media = vec![];
    if let Some(m) = s.media.as_ref().filter(|_| playing) {
        let text = if m.artist.is_empty() { m.title.clone() } else { format!("{}, {}", m.title, m.artist) };
        media.push(Content { cover: m.cover.clone(), aside: m.artist.clone(), ..Content::new(Part::Playing, "", &m.title, text.clone()) });
        // The icon shows what a click will do.
        let (icon, does) = if m.playing { ("\u{F8AE}", "Pause") } else { ("\u{F5B0}", "Play") };
        media.push(Content::new(Part::Play, icon, "", format!("{does} {text}")));
    }
    let mut waiting = vec![];
    if let Notes::On(all) = notes && !all.is_empty() {
        let mut from: Vec<&platform::notes::Note> = vec![];
        for n in all { if from.len() < 3 && !from.iter().any(|f| f.app == n.app) { from.push(n) } }
        let count = all.len().to_string();
        let label = if all.len() == 1 { "1 notification".into() } else { format!("{count} notifications") };
        waiting.push(Content { faces: from.into_iter().map(|n| n.icon.clone()).collect(), ..Content::new(Part::Notes, "", &count, label) });
    }
    let (icon, label) = match s.network {
        Network::Offline => (GLOBE, "Not connected".into()),
        // The same globe as in Windows. What is connected is still said in words.
        Network::Wired { internet: false } => (GLOBE, "Wired network connected, no internet".into()),
        Network::Wifi { internet: false, .. } => (GLOBE, "Wi-Fi connected, no internet".into()),
        Network::Wired { .. } => ("\u{E839}", "Wired network connected".into()),
        Network::Wifi { bars, .. } => (["\u{E872}", "\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}"][bars.min(4) as usize], format!("Wi-Fi connected, {} of 4 bars", bars.min(4))),
    };
    let mut status = vec![Content::new(Part::Network, icon, "", label)];
    if let Some(v) = s.volume {
        let icon = if v.muted { "\u{E74F}" } else { match v.percent { 0 => "\u{E992}", 1..=33 => "\u{E993}", 34..=66 => "\u{E994}", _ => "\u{E995}" } };
        status.push(Content::new(Part::Volume, icon, "", if v.muted { "Volume muted".into() } else { format!("Volume {}%", v.percent) }));
    }
    if let Some(b) = s.battery {
        let icon = if b.plugged_in { CHARGING } else { BATTERY }[(b.percent as usize + 5) / 10];
        status.push(Content::new(Part::Battery, icon, &format!("{}%", b.percent), format!("Battery {}%{}", b.percent, if b.plugged_in { ", plugged in" } else { "" })));
    }
    let (date, time) = clock.rsplit_once("   ").unwrap_or(("", clock));
    let middle = vec![Content { aside: time.into(), ..Content::new(Part::Clock, "", date, clock.into()) }];
    [(Side::Left, left), (Side::Middle, middle), (Side::Clock, media), (Side::Notes, waiting), (Side::Status, status)].into_iter().filter(|g| !g.1.is_empty()).collect()
}

/// Whether the middle group (left, width) clears its neighbours.
pub fn fits(left_end: f32, middle: (f32, f32), right_start: f32, gap: f32) -> bool {
    middle.0 >= left_end + gap && middle.0 + middle.1 + gap <= right_start
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn middle_needs_room_on_both_sides() {
        assert!(fits(100., (200., 300.), 600., 8.));
        assert!(!fits(195., (200., 300.), 600., 8.));
        assert!(!fits(100., (200., 300.), 505., 8.));
    }
    use platform::status::{Battery, Media, Volume};
    fn labels(s: &Status, playing: bool) -> Vec<String> { groups("Notes", s, "Thu 24 Dec   9:41", playing, &Notes::Off).into_iter().flat_map(|g| g.1).map(|c| c.label).collect() }

    #[test]
    fn desktop_pc_without_battery_or_sound() {
        assert_eq!(labels(&Status::default(), true), ["Activities", "Main menu", "Notes", "Thu 24 Dec   9:41", "Not connected"]);
    }
    #[test]
    fn says_when_there_is_no_internet() {
        for (network, label) in [(Network::Wifi { bars: 4, internet: false }, "Wi-Fi connected, no internet"), (Network::Wired { internet: false }, "Wired network connected, no internet"), (Network::Offline, "Not connected")] {
            let all = groups("", &Status { network, ..Default::default() }, "", true, &Notes::Off);
            let c = all.iter().flat_map(|g| &g.1).find(|c| c.part == Part::Network).unwrap();
            assert_eq!((c.icon, c.label.as_str()), (GLOBE, label));
        }
    }
    #[test]
    fn full_status_is_described_in_words() {
        let s = Status { network: Network::Wifi { bars: 3, internet: true }, battery: Some(Battery { percent: 100, plugged_in: true }), volume: Some(Volume { percent: 45, muted: true }), media: Some(Media { title: "Low Water".into(), artist: "Harbour Lights".into(), playing: true, next: true, ..Default::default() }), ..Default::default() };
        assert_eq!(labels(&s, true)[4..9], ["Low Water, Harbour Lights", "Pause Low Water, Harbour Lights", "Wi-Fi connected, 3 of 4 bars", "Volume muted", "Battery 100%, plugged in"]);
        assert!(!labels(&s, false).iter().any(|l| l.contains("Low Water")));
    }
    #[test]
    fn notifications_show_each_app_once() {
        let of = |apps: &[&str]| {
            let all = apps.iter().map(|a| platform::notes::Note { id: 0, app: shell_core::apps::App::new(a, None, None), icon: None, title: String::new(), text: String::new(), at: 0, ..Default::default() }).collect();
            groups("", &Status::default(), "", true, &Notes::On(all)).into_iter().find(|g| g.0 == Side::Notes).map(|g| (g.1[0].faces.len(), g.1[0].label.clone()))
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&["Mail"]), Some((1, "1 notification".into())));
        assert_eq!(of(&["Mail", "Mail", "Chat", "News", "Calendar"]), Some((3, "5 notifications".into())));
    }
    #[test]
    fn every_level_has_an_icon() {
        for p in 0..=100 { for plugged_in in [false, true] {
            groups("", &Status { battery: Some(Battery { percent: p, plugged_in }), volume: Some(Volume { percent: p, muted: false }), network: Network::Wifi { bars: p, internet: true }, ..Default::default() }, "", true, &Notes::Off);
        } }
    }
}
