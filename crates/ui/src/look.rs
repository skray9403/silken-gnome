//! What a theme decides. Only values, never code, so another theme can't slow drawing down.
use platform::gfx::Rgba;
use platform::theme::Rgb;
use shell_core::scene::Picture;

/// How the desktop shows through a panel: `base + keep * backdrop`, with the backdrop's colours made stronger first.
/// A high `base` keeps light panels light over a dark window. A low `keep` keeps text readable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix { pub base: [f32; 3], pub keep: f32, pub strength: f32 }

/// The colours for light or dark mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub accent: Rgb,
    pub mix: Mix,
    /// The same behind the window overview, which lies over everything and lets more through.
    pub veil: Mix,
    /// Panels when transparency is off, and our own windows.
    pub solid: Rgb,
    /// A group of controls on a panel.
    pub card: Rgba,
    pub text: Rgb,
    pub text2: Rgb,
    /// Under the pointer, behind a button, and while pressed.
    pub fill: Rgba,
    pub press: Rgba,
    /// The mark of an app that wants attention.
    pub alert: Rgb,
    /// Lines between things.
    pub line: Rgba,
    /// A panel's border, and the brighter part of it along the top.
    pub edge: Rgba,
    pub shine: Rgba,
    pub shadow: Rgba,
    /// How much accent colour a selected row has.
    pub pick: f32,
    /// The tile behind app icons, from top to bottom.
    pub tile: [Rgb; 2],
}

/// Pixels at 100% scaling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radius { pub small: f32, pub medium: f32, /** A group of controls. */ pub card: f32, /** The dock and the launcher. */ pub large: f32, /** Panels that hold cards. */ pub panel: f32 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size { pub small: f32, pub body: f32, pub list: f32, pub input: f32, pub title: f32 }

/// Milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    /// A label or highlight appearing.
    pub quick: u32,
    pub close: u32,
    pub open: u32,
    /// Something changing its place or size.
    pub travel: u32,
}

/// How something settles. `period` is in milliseconds, and shorter is faster. A `damping` of 1 never goes too far;
/// the lower it is, the more it swings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring { pub period: u32, pub damping: f32 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springs {
    /// Icons making room, and pieces of the bar changing their width.
    pub place: Spring,
    /// Icons growing under the pointer. This happens all the time, so it hardly swings.
    pub follow: Spring,
    /// The mark under an app.
    pub mark: Spring,
    /// An icon let go after being pressed.
    pub release: Spring,
    /// A panel opening and closing.
    pub panel: Spring,
    pub leave: Spring,
    /// The notch changing its shape. It is the liveliest piece, so it swings a little.
    pub notch: Spring,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// What it is called in the settings file, and to the user.
    pub id: &'static str,
    pub name: &'static str,
    pub light: Shade,
    pub dark: Shade,
    pub radius: Radius,
    pub size: Size,
    pub time: Time,
    pub springs: Springs,
    /// The wallpaper for light and dark.
    pub wall: Picture,
    /// Width and height of the mark under the app in front, and the width under the other running ones and the ones that want attention.
    pub mark: [f32; 4],
}

const WHITE: f32 = 1.;
const INK: [f32; 3] = [0.078, 0.102, 0.141];
const fn ink(a: f32) -> Rgba { [INK[0], INK[1], INK[2], a] }
const fn white(a: f32) -> Rgba { [WHITE, WHITE, WHITE, a] }

/// Calm water. The theme of version 1.0, and the one that the others are measured by.
pub const TIDE: Look = Look {
    id: "tide", name: "Tide",
    light: Shade {
        accent: [11, 122, 117], alert: [168, 72, 0],
        mix: Mix { base: [0.876, 0.886, 0.890], keep: 0.08, strength: 2.4 },
        veil: Mix { base: [0.80, 0.805, 0.81], keep: 0.19, strength: 2.6 },
        solid: [241, 244, 245], card: white(1.),
        text: [18, 23, 27], text2: [74, 84, 93],
        fill: ink(0.065), press: ink(0.13), line: ink(0.11),
        edge: white(0.45), shine: white(0.95), shadow: [0.07, 0.13, 0.19, 0.30],
        pick: 0.16, tile: [[255, 255, 255], [238, 241, 244]],
    },
    dark: Shade {
        accent: [99, 212, 200], alert: [255, 180, 84],
        mix: Mix { base: [0.046, 0.060, 0.074], keep: 0.08, strength: 2.2 },
        veil: Mix { base: [0.085, 0.098, 0.118], keep: 0.15, strength: 2.4 },
        solid: [16, 20, 25], card: [0.110, 0.133, 0.157, 1.],
        text: [245, 247, 248], text2: [181, 191, 200],
        fill: white(0.085), press: white(0.17), line: white(0.10),
        edge: white(0.10), shine: white(0.24), shadow: [0., 0., 0., 0.50],
        pick: 0.24, tile: [[58, 63, 71], [40, 44, 51]],
    },
    radius: Radius { small: 9., medium: 13., card: 18., large: 22., panel: 26. },
    size: Size { small: 11., body: 12., list: 13., input: 17., title: 18. },
    time: Time { quick: 70, close: 90, open: 120, travel: 150 },
    springs: Springs {
        place: Spring { period: 48, damping: 0.72 }, follow: Spring { period: 45, damping: 0.85 }, mark: Spring { period: 40, damping: 0.6 },
        release: Spring { period: 36, damping: 0.45 }, panel: Spring { period: 46, damping: 0.74 }, leave: Spring { period: 40, damping: 1. }, notch: Spring { period: 62, damping: 0.72 },
    },
    wall: Picture::Files {
        whole: [include_bytes!("wall/tide-light.jpg"), include_bytes!("wall/tide-dark.jpg")],
        small: [include_bytes!("wall/tide-light-small.jpg"), include_bytes!("wall/tide-dark-small.jpg")],
    },
    mark: [18., 3.5, 5., 27.],
};
