//! The themes to choose from. Tests check that everything can be read in each of them, over any wallpaper.
//! Palettes known from editors keep their own names and are credited in tools/licences/themes.txt.
//! Some of their colours are a little lighter or darker here, because text on glass needs more contrast than in an editor.
use crate::look::{Look, Mix, Radius, Shade, Spring, Springs, TIDE, Time};
use platform::gfx::Rgba;
use platform::theme::Rgb;
use platform::wallpaper::Ask;
use shell_core::scene::{Kind, Picture};
use std::path::Path;

const fn radius(small: f32, medium: f32, card: f32, large: f32, panel: f32) -> Radius { Radius { small, medium, card, large, panel } }
const ROUND: Radius = radius(11., 16., 22., 26., 32.);
const SOFT: Radius = TIDE.radius;
const MID: Radius = radius(8., 11., 14., 18., 20.);
const TIGHT: Radius = radius(6., 9., 11., 14., 16.);
const SHARP: Radius = radius(3., 4., 5., 6., 8.);

const PILL: [f32; 4] = TIDE.mark;
const BAR: [f32; 4] = [22., 2.5, 7., 30.];
const DOT: [f32; 4] = [14., 4., 4., 24.];

const fn rgb(c: u32) -> Rgb { [(c >> 16) as u8, (c >> 8) as u8, c as u8] }
const fn rgba(c: u32, a: f32) -> Rgba { let [r, g, b] = rgb(c); [r as f32 / 255., g as f32 / 255., b as f32 / 255., a] }
/// A colour, less `by`.
const fn less(c: u32, by: f32) -> [f32; 3] { let [r, g, b, _] = rgba(c, 1.); [(r - by).max(0.), (g - by).max(0.), (b - by).max(0.)] }

/// `glass` is how much shows through, compared with Tide, and `pick` how much accent a selected row has.
/// The colours are the panel, a card, text, second text, accent, attention, and the top and bottom of an icon's tile.
const fn light(glass: f32, pick: f32, c: [u32; 8]) -> Shade {
    Shade {
        mix: Mix { base: less(c[0], 0.07 * glass), keep: TIDE.light.mix.keep * glass, strength: TIDE.light.mix.strength },
        veil: Mix { base: less(c[0], 0.14 * glass), keep: TIDE.light.veil.keep * glass, strength: TIDE.light.veil.strength },
        fill: rgba(c[2], 0.065), press: rgba(c[2], 0.13), line: rgba(c[2], 0.11),
        ..shade(TIDE.light, pick, c)
    }
}
const fn dark(glass: f32, pick: f32, c: [u32; 8]) -> Shade {
    Shade {
        mix: Mix { base: less(c[0], 0.02 * glass), keep: TIDE.dark.mix.keep * glass, strength: TIDE.dark.mix.strength },
        veil: Mix { base: less(c[0], -0.02 * glass), keep: TIDE.dark.veil.keep * glass, strength: TIDE.dark.veil.strength },
        fill: rgba(c[2], 0.085), press: rgba(c[2], 0.17), line: rgba(c[2], 0.10),
        ..shade(TIDE.dark, pick, c)
    }
}
const fn shade(like: Shade, pick: f32, c: [u32; 8]) -> Shade {
    Shade { solid: rgb(c[0]), card: rgba(c[1], 1.), text: rgb(c[2]), text2: rgb(c[3]), accent: rgb(c[4]), alert: rgb(c[5]), tile: [rgb(c[6]), rgb(c[7])], pick, ..like }
}
const fn look(id: &'static str, name: &'static str, [light, dark]: [Shade; 2], radius: Radius, mark: [f32; 4], kind: Kind, colours: [&'static [u32]; 2]) -> Look {
    Look { id, name, light, dark, radius, mark, wall: Picture::Drawn { kind, colours }, ..TIDE }
}

pub static LOOKS: [Look; 17] = [
    TIDE,
    // GNOME 48+ Libadwaita palette & critically-damped motion (zero bounce).
    Look {
        time: Time { quick: 100, close: 150, open: 220, travel: 220 },
        springs: Springs {
            place: Spring { period: 50, damping: 1.0 },
            follow: Spring { period: 42, damping: 1.0 },
            mark: Spring { period: 44, damping: 0.98 },
            release: Spring { period: 44, damping: 0.98 },
            panel: Spring { period: 52, damping: 1.0 },
            leave: Spring { period: 44, damping: 1.0 },
            notch: Spring { period: 54, damping: 0.98 },
        },
        ..look("adwaita", "Adwaita", [
            light(0.28, 0.160, [0xFAFAFA, 0xFFFFFF, 0x1E1E1E, 0x4A4A4F, 0x1C71D8, 0xC64600, 0xFFFFFF, 0xEBEBEB]),
            dark(0.28, 0.187, [0x1E1E1E, 0x2E2E2E, 0xFFFFFF, 0xC0BFBC, 0x62A0EA, 0xFF7800, 0x3D3846, 0x241F31]),
        ], MID, DOT, Kind::Hills, [
            &[0xDDE8F8, 0xC4DCF7, 0xFFFFFF, 0x99C1F1, 0x62A0EA, 0x3584E4, 0x1C71D8, 0x1A5FB4],
            &[0x161618, 0x1E2633, 0x3584E4, 0x24344D, 0x1E2A3D, 0x192230, 0x151B24, 0x111317],
        ])
    },
    // The colours of Catppuccin Latte / Mocha, MIT.
    look("catppuccin", "Catppuccin", [
        light(0.28, 0.160, [0xEFF1F5, 0xFFFFFF, 0x464961, 0x62657C, 0x8839EF, 0xB74808, 0xFFFFFF, 0xE6E9EF]),
        dark(0.46, 0.187, [0x1E1E2E, 0x313244, 0xCDD6F4, 0xA6ADC8, 0xCBA6F7, 0xFAB387, 0x45475A, 0x313244]),
    ], SOFT, PILL, Kind::Hills, [
        &[0xDCE0F5, 0xF7DFF0, 0xFFFFFF, 0xD9C3F5, 0xB9BDF8, 0x93B0F5, 0x7F9BE0, 0x6D7FC4],
        &[0x11111B, 0x3A3052, 0xF5C2E7, 0x5B4A7C, 0x4A4570, 0x393A60, 0x2A2B48, 0x1C1C2E],
    ]),
    // The colours of Tokyo Night / Day, Apache-2.0.
    look("tokyo-night", "Tokyo Night", [
        light(0.28, 0.160, [0xE1E2E7, 0xF4F5F9, 0x2B3A67, 0x515C87, 0x235FB1, 0x9C5100, 0xF8F9FC, 0xDDE0EA]),
        dark(0.28, 0.240, [0x1A1B26, 0x24283B, 0xC0CAF5, 0xAAB2D8, 0x7AA2F7, 0xFF9E64, 0x3B4261, 0x292E42]),
    ], MID, BAR, Kind::City, [
        &[0xB7C9F2, 0xF3D9E6, 0xFFF3E0, 0xA9B8E0, 0x8A9CD0, 0x6C7FB8, 0x5567A0],
        &[0x0C0E18, 0x3B2F63, 0xFF9E64, 0x2F3461, 0x242849, 0x1A1D36, 0x101222],
    ]),
    // The colours of Dracula Classic / Alucard, MIT.
    look("dracula", "Dracula", [
        light(0.64, 0.160, [0xFFFBEB, 0xFFFEF8, 0x1F1F1F, 0x686249, 0x644AC9, 0xA34D14, 0xFFFEFA, 0xF1ECD9]),
        dark(0.46, 0.240, [0x282A36, 0x383A4C, 0xF8F8F2, 0xBFC3D9, 0xC097F9, 0xFFB86C, 0x525568, 0x44475A]),
    ], SOFT, PILL, Kind::Moon, [
        &[0xE9E0FA, 0xFFEEDD, 0xFFFFFF, 0xCDBFF0, 0xAE9CE4, 0x8A76D0, 0x6A55B4],
        &[0x14151D, 0x4A3A6B, 0xF8F8F2, 0x57457F, 0x41365F, 0x2E2B45, 0x1C1D2A],
    ]),
    // The colours of Nord, MIT.
    look("nord", "Nord", [
        light(1., 0.160, [0xECEFF4, 0xFFFFFF, 0x2E3440, 0x4B5468, 0x4F6C90, 0x8D5C4C, 0xFFFFFF, 0xE5E9F0]),
        dark(0.46, 0.240, [0x2E3440, 0x3B4252, 0xECEFF4, 0xD8DEE9, 0x88C0D0, 0xEBCB8B, 0x566076, 0x434C5E]),
    ], TIGHT, BAR, Kind::Peaks, [
        &[0xC9DCEA, 0xEEF3F8, 0xA3BE8C, 0xB7C9DA, 0x92ABC4, 0x6F8DB0, 0x5A7699],
        &[0x1C212B, 0x34475A, 0x8FBCBB, 0x48617A, 0x3A4C62, 0x2C394B, 0x1F2733],
    ]),
    // The colours of Gruvbox, MIT.
    look("gruvbox", "Gruvbox", [
        light(0.64, 0.160, [0xFBF1C7, 0xFFFAEB, 0x3C3836, 0x645A53, 0xAF3A03, 0x076678, 0xFFFBEA, 0xEBDBB2]),
        dark(0.28, 0.187, [0x282828, 0x3C3836, 0xEBDBB2, 0xBDAE93, 0xFAC037, 0x92AFA4, 0x5A5049, 0x3F3A37]),
    ], TIGHT, PILL, Kind::Arcs, [
        &[0xFBF1C7, 0xF2E5BC, 0xCC241D, 0xD65D0E, 0xD79921, 0x98971A, 0x689D6A, 0x458588],
        &[0x1D2021, 0x282828, 0xCC241D, 0xD65D0E, 0xD79921, 0x98971A, 0x689D6A, 0x458588],
    ]),
    // The colours of Rosé Pine Dawn / Main, MIT.
    look("rose-pine", "Rosé Pine", [
        light(0.46, 0.160, [0xFAF4ED, 0xFFFDF9, 0x464261, 0x65617F, 0xA7566E, 0x966421, 0xFFFDFA, 0xF2E9E1]),
        dark(0.46, 0.240, [0x191724, 0x26233A, 0xE0DEF4, 0xB0ACC8, 0xEBBCBA, 0xF6C177, 0x403D52, 0x2A273F]),
    ], ROUND, PILL, Kind::Pines, [
        &[0xF2D9D3, 0xFAEADB, 0xFFF8EE, 0xDCB9BB, 0xB99BB0, 0x8C7D9E, 0x56657F],
        &[0x16141F, 0x4A3550, 0xEBBCBA, 0x4D3F63, 0x38324F, 0x27253C, 0x171522],
    ]),
    // The colours of Solarized, MIT.
    look("solarized", "Solarized", [
        light(0.46, 0.160, [0xFDF6E3, 0xFFFCF3, 0x073642, 0x506870, 0x2075B0, 0xC34815, 0xFFFDF5, 0xEEE8D5]),
        dark(0.28, 0.240, [0x002B36, 0x073642, 0xEEE8D5, 0xA1ACA9, 0x63BBB4, 0xD7A54C, 0x1D4D59, 0x0B3C49]),
    ], MID, BAR, Kind::Discs, [
        &[0xEEE8D5, 0xFDF6E3, 0xB58900, 0xCB4B16, 0x2AA198, 0x268BD2],
        &[0x001F27, 0x073642, 0xB58900, 0xCB4B16, 0x2AA198, 0x268BD2],
    ]),
    // The colours of One Dark / One Light by Atom, MIT.
    look("one", "One", [
        light(0.46, 0.160, [0xFAFAFA, 0xFFFFFF, 0x383A42, 0x646772, 0x386AD5, 0x986801, 0xFFFFFF, 0xEEEEF0]),
        dark(0.28, 0.214, [0x282C34, 0x353B45, 0xDFE3EA, 0xB0B7C3, 0x6DB5F1, 0xD7A678, 0x4E5564, 0x3B414D]),
    ], MID, PILL, Kind::Ribbons, [
        &[0xEEF1F8, 0xDFE6F7, 0xFFFFFF, 0x4078F2, 0xA626A4, 0x0184BC, 0x50A14F],
        &[0x1B1E24, 0x282C34, 0xFFFFFF, 0x61AFEF, 0xC678DD, 0x56B6C2, 0x98C379],
    ]),
    // Ours.
    look("graphite", "Graphite", [
        light(1., 0.160, [0xF2F2F3, 0xFFFFFF, 0x18181A, 0x55555B, 0x303036, 0xA84800, 0xFFFFFF, 0xECECEE]),
        dark(0.82, 0.240, [0x161617, 0x232325, 0xF4F4F5, 0xB7B7BD, 0xD9D9DE, 0xFFB454, 0x46464A, 0x303033]),
    ], MID, BAR, Kind::Contours, [
        &[0xE4E4E6, 0xF4F4F5, 0xFFFFFF, 0x9A9AA2],
        &[0x0E0E0F, 0x232326, 0xFFFFFF, 0x6A6A72],
    ]),
    // Ours, true black, for OLED screens.
    look("eclipse", "Eclipse", [
        light(1., 0.160, [0xFFFFFF, 0xF4F4F4, 0x000000, 0x4A4A4A, 0x8A5A00, 0xB3261E, 0xFFFFFF, 0xF0F0F0]),
        dark(1., 0.240, [0x000000, 0x121212, 0xFFFFFF, 0xB8B8B8, 0xFFC46B, 0xFF8A7A, 0x2A2A2A, 0x181818]),
    ], ROUND, DOT, Kind::Eclipse, [
        &[0xFFFFFF, 0xF1ECE3, 0xD79A3A],
        &[0x000000, 0x050505, 0xFFC46B],
    ]),
    // Ours, after old green screens.
    look("phosphor", "Phosphor", [
        light(1., 0.160, [0xEAF3EA, 0xF8FCF8, 0x0D2414, 0x3C5A45, 0x0F7A35, 0x9A5200, 0xFAFDFA, 0xDFEADF]),
        dark(0.64, 0.240, [0x07100A, 0x0E1C12, 0xC8F7D2, 0x86C698, 0x4DFF88, 0xFFB000, 0x1D3826, 0x12251A]),
    ], SHARP, BAR, Kind::Scope, [
        &[0xD8E8D8, 0xEEF6EE, 0x0F7A35],
        &[0x030805, 0x07180D, 0x4DFF88],
    ]),
    // Ours, an eighties night drive.
    look("neon", "Neon", [
        light(1., 0.160, [0xF8EFFB, 0xFFFFFF, 0x2B1340, 0x674A7D, 0xB8148C, 0x8A5A00, 0xFFFFFF, 0xF1E2F6]),
        dark(0.82, 0.240, [0x190F2E, 0x271946, 0xF6ECFF, 0xC5B0E0, 0xFF5FC8, 0xFFC857, 0x46307A, 0x2E1F55]),
    ], SOFT, BAR, Kind::Drive, [
        &[0xB9B4FF, 0xFFD0E6, 0xFF8FB8, 0xFF5FA8, 0xFFFFFF],
        &[0x0B0620, 0x5A1A6E, 0xFFB84D, 0xFF3D9A, 0x36E0FF],
    ]),
    // Ours.
    look("blossom", "Blossom", [
        light(0.64, 0.160, [0xFDF1F4, 0xFFFFFF, 0x40202C, 0x7A5262, 0xC2386B, 0x3D6B1F, 0xFFFFFF, 0xF9E4EA]),
        dark(0.64, 0.240, [0x24171D, 0x35232B, 0xFBEAF0, 0xD3B0BE, 0xFF9DBD, 0xB8D98A, 0x57404A, 0x3F2C35]),
    ], ROUND, DOT, Kind::Petals, [
        &[0xFBD9E3, 0xFFF1EE, 0xFFFFFF, 0xF7B3C8, 0xF28FB0, 0xFFD7C9],
        &[0x1B0F15, 0x4A2536, 0xFFD0DD, 0xA14A6E, 0xD06A92, 0x7A3A5A],
    ]),
    // Ours.
    look("dune", "Dune", [
        light(0.82, 0.160, [0xF8F0E6, 0xFFFAF4, 0x35241A, 0x6D5443, 0xA8481C, 0x1F6470, 0xFFFCF8, 0xF0E2D1]),
        dark(0.64, 0.240, [0x211915, 0x322720, 0xF7EBDE, 0xCDB5A0, 0xF0A070, 0x7CC7D0, 0x56453A, 0x3D312A]),
    ], SOFT, PILL, Kind::Dunes, [
        &[0xF3CFA8, 0xFBE9D2, 0xFFF6E6, 0xEAB884, 0xDC9A62, 0xC67A48, 0xA85C36],
        &[0x160F12, 0x6B3A2E, 0xFFD2A0, 0x8A4A34, 0x693728, 0x47271F, 0x2A1815],
    ]),
    // Ours.
    look("fern", "Fern", [
        light(0.82, 0.160, [0xEFF5EE, 0xFFFFFF, 0x17261B, 0x4C6151, 0x2B7040, 0xA34A00, 0xFFFFFF, 0xE2ECE1]),
        dark(0.82, 0.240, [0x131C16, 0x1F2C23, 0xECF5ED, 0xAEC5B3, 0x86D79A, 0xFFBF69, 0x3B5041, 0x28382D]),
    ], SOFT, PILL, Kind::Forest, [
        &[0xCFE3D2, 0xF2F6E4, 0xFFFDF0, 0xA9CBB0, 0x7FAE8C, 0x558A68, 0x336A4B],
        &[0x0A120E, 0x2B4A3A, 0xDFF0C8, 0x33584A, 0x264537, 0x1A3227, 0x0E1F17],
    ]),
];

/// The theme with this name in the settings. Tide, if there is none.
pub fn find(id: &str) -> &'static Look { LOOKS.iter().find(|l| l.id == id).unwrap_or(&LOOKS[0]) }

/// What the pictures of a theme are called on disk, for light and dark. Tide's have had theirs since version 1.0.
fn files(l: &Look) -> [String; 2] { ["light", "dark"].map(|m| if l.id == TIDE.id { format!("wallpaper-{m}.jpg") } else { format!("wallpaper-{}-{m}.jpg", l.id) }) }
/// The names of all of them.
pub fn all_files() -> Vec<String> { LOOKS.iter().flat_map(files).collect() }
/// What to tell Windows about the wallpaper: this theme's, or with no mode the user's own.
pub fn wallpaper(l: &Look, dir: &Path, dark: Option<bool>) -> Ask { Ask { dir: dir.into(), picture: l.wall, files: files(l), all: all_files(), dark } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_has_a_name_of_its_own_that_can_be_a_file_name() {
        for (i, l) in LOOKS.iter().enumerate() {
            assert!(!l.name.is_empty() && l.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{}", l.id);
            assert!(LOOKS[..i].iter().all(|o| o.id != l.id && o.name != l.name), "{} is there twice", l.id);
            assert!(std::ptr::eq(find(l.id), l));
        }
        assert_eq!([find("").id, find("something later").id, shell_core::settings::Settings::default().theme.as_str()], ["tide", "tide", "adwaita"]);
    }
    /// Draws the wallpapers into `target/pictures`: cargo test --profile fast -p ui wallpapers -- --ignored --nocapture
    #[test]
    #[ignore = "makes pictures to look at"]
    fn wallpapers() {
        let _session = platform::window::start().unwrap().expect("another copy is running");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
        std::fs::create_dir_all(&dir).unwrap();
        for l in &LOOKS { for dark in [false, true] {
            let Picture::Drawn { kind, colours } = &l.wall else { continue };
            let t = std::time::Instant::now();
            let px = shell_core::scene::draw(*kind, colours[dark as usize], dark, platform::wallpaper::SIZE);
            let took = t.elapsed();
            let file = platform::picture::jpeg(&px, platform::wallpaper::SIZE).unwrap();
            println!("{} dark={dark}: {took:?} to draw, {} KB", l.name, file.len() / 1024);
            std::fs::write(dir.join(format!("wall-{}-{}.jpg", l.id, if dark { "dark" } else { "light" })), file).unwrap();
        } }
    }
}
