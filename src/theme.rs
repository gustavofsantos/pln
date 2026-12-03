//! Colors that follow the terminal's own background.
//!
//! The striped rows and the cell bar need a background a little different from the
//! terminal's. A fixed gray is right on a dark theme and far too dark on a light one, so pln
//! asks the terminal for its background color (OSC 11) and mixes it toward black on a light
//! background, toward white on a dark one.

use ratatui::style::Color;

/// How far the stripe moves from the background toward black (light themes).
const DARKEN: f32 = 0.07;
/// How far the stripe moves from the background toward white (dark themes).
const LIGHTEN: f32 = 0.08;
/// How far the backgrounds of a diff move from the background toward green, red or yellow.
const TINT_LIGHT: f32 = 0.22;
const TINT_DARK: f32 = 0.25;
/// How long to wait for the terminal to tell its background; one that cannot answer is
/// usually detected sooner.
const QUERY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(250);

/// What `--theme` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    /// Ask the terminal; guess from `COLORFGBG` when it does not answer.
    #[default]
    Auto,
    Light,
    Dark,
}

impl Choice {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "auto" => Some(Choice::Auto),
            "light" => Some(Choice::Light),
            "dark" => Some(Choice::Dark),
            _ => None,
        }
    }
}

/// The colors derived from the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// The background of every other row and of the cell bar.
    pub stripe: Color,
    /// The cursor's cell name, row number and column name: the terminal's own yellow on a
    /// dark background; on a light one, where yellow fades, a dark amber.
    pub accent: Color,
    /// The backgrounds of rows and cells a diff added, removed and changed: the background
    /// tinted green, red and yellow.
    pub added: Color,
    pub removed: Color,
    pub changed: Color,
    /// The text of what a diff added and removed, where a background alone would not tell:
    /// the old and new halves of a changed cell, and the marks.
    pub added_text: Color,
    pub removed_text: Color,
}

impl Default for Theme {
    /// A dark gray from the 256-color palette, for when nothing is known: right on the dark
    /// themes most terminals start with.
    fn default() -> Self {
        Self {
            stripe: Color::Indexed(235),
            accent: Color::Yellow,
            added: Color::Indexed(22),
            removed: Color::Indexed(52),
            changed: Color::Indexed(58),
            added_text: Color::Indexed(114),
            removed_text: Color::Indexed(210),
        }
    }
}

impl Theme {
    /// The theme for a background color given as 8-bit RGB.
    pub fn from_background(background: (u8, u8, u8)) -> Self {
        let light = is_light(background);
        let stripe = if light {
            mix(background, (0, 0, 0), DARKEN)
        } else {
            mix(background, (255, 255, 255), LIGHTEN)
        };
        let tint = |color: (u8, u8, u8)| {
            let (r, g, b) = mix(
                background,
                color,
                if light { TINT_LIGHT } else { TINT_DARK },
            );
            Color::Rgb(r, g, b)
        };
        let rgb = |(r, g, b): (u8, u8, u8)| Color::Rgb(r, g, b);
        Self {
            stripe: Color::Rgb(stripe.0, stripe.1, stripe.2),
            accent: if light {
                Color::Rgb(166, 98, 0)
            } else {
                Color::Yellow
            },
            added: tint((40, 200, 60)),
            removed: tint((230, 40, 40)),
            changed: tint((230, 190, 0)),
            added_text: rgb(if light { (0, 120, 30) } else { (120, 220, 120) }),
            removed_text: rgb(if light {
                (190, 20, 20)
            } else {
                (255, 120, 120)
            }),
        }
    }

    /// The theme `choice` gives. `Auto` asks the terminal for its background, which has to
    /// happen before the terminal is taken over: its answer arrives as input.
    pub fn detect(choice: Choice) -> Self {
        match choice {
            Choice::Light => Self::from_background(background_of(Choice::Light)),
            Choice::Dark => Self::from_background(background_of(Choice::Dark)),
            Choice::Auto => {
                let mut options = terminal_colorsaurus::QueryOptions::default();
                options.timeout = QUERY_TIMEOUT;
                if let Ok(color) = terminal_colorsaurus::background_color(options) {
                    return Self::from_background(color.scale_to_8bit());
                }
                match std::env::var("COLORFGBG")
                    .ok()
                    .as_deref()
                    .and_then(light_from_colorfgbg)
                {
                    Some(true) => Self::from_background(background_of(Choice::Light)),
                    Some(false) => Self::from_background(background_of(Choice::Dark)),
                    None => Self::default(),
                }
            }
        }
    }
}

/// A typical background of a theme, when only its kind is known.
fn background_of(choice: Choice) -> (u8, u8, u8) {
    match choice {
        Choice::Light => (255, 255, 255),
        Choice::Dark | Choice::Auto => (30, 30, 30),
    }
}

/// Whether a color is closer to white than to black, by its relative luminance (sRGB,
/// linearized, as WCAG measures it).
pub fn is_light(color: (u8, u8, u8)) -> bool {
    luminance(color) > 0.18
}

fn luminance((r, g, b): (u8, u8, u8)) -> f32 {
    let linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// `from` moved `amount` (0 to 1) of the way to `to`, channel by channel.
pub fn mix(from: (u8, u8, u8), to: (u8, u8, u8), amount: f32) -> (u8, u8, u8) {
    let channel = |a: u8, b: u8| {
        let value = f32::from(a) + (f32::from(b) - f32::from(a)) * amount.clamp(0.0, 1.0);
        // In 0..=255 after the clamp, so the cast keeps the value.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let value = value.round().clamp(0.0, 255.0) as u8;
        value
    };
    (
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

/// What `COLORFGBG` ("foreground;background" as palette indexes, set by some terminals)
/// says about the background: light for 7 and 9 to 15 (except 8, dark gray).
fn light_from_colorfgbg(value: &str) -> Option<bool> {
    let background: u8 = value.rsplit(';').next()?.trim().parse().ok()?;
    Some(matches!(background, 7 | 9..=15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_backgrounds() {
        assert!(is_light((255, 255, 255)));
        assert!(is_light((253, 246, 227))); // a cream "solarized light"
        assert!(is_light((238, 240, 242)));
        assert!(!is_light((0, 0, 0)));
        assert!(!is_light((30, 30, 30)));
        assert!(!is_light((40, 42, 54)));
        assert!(!is_light((0, 43, 54))); // "solarized dark"
    }

    #[test]
    fn mixing_moves_part_of_the_way() {
        assert_eq!(mix((0, 0, 0), (255, 255, 255), 0.0), (0, 0, 0));
        assert_eq!(mix((0, 0, 0), (255, 255, 255), 1.0), (255, 255, 255));
        assert_eq!(mix((200, 100, 0), (0, 0, 0), 0.5), (100, 50, 0));
    }

    #[test]
    fn the_stripe_darkens_a_light_background_and_lightens_a_dark_one() {
        let Color::Rgb(r, g, b) = Theme::from_background((255, 255, 255)).stripe else {
            panic!("an RGB color");
        };
        assert!(r < 255 && r > 220 && r == g && g == b, "{r} {g} {b}");
        let Color::Rgb(r, g, b) = Theme::from_background((30, 30, 30)).stripe else {
            panic!("an RGB color");
        };
        assert!(r > 30 && r < 60 && r == g && g == b, "{r} {g} {b}");
        // The tint of the background stays.
        let Color::Rgb(r, _, b) = Theme::from_background((253, 246, 227)).stripe else {
            panic!("an RGB color");
        };
        assert!(r > b);
    }

    #[test]
    fn colorfgbg() {
        assert_eq!(light_from_colorfgbg("15;0"), Some(false));
        assert_eq!(light_from_colorfgbg("0;15"), Some(true));
        assert_eq!(light_from_colorfgbg("0;default;15"), Some(true));
        assert_eq!(light_from_colorfgbg("0;8"), Some(false));
        assert_eq!(light_from_colorfgbg("junk"), None);
    }

    #[test]
    fn choices() {
        assert_eq!(Choice::parse("light"), Some(Choice::Light));
        assert_eq!(Choice::parse("auto"), Some(Choice::Auto));
        assert_eq!(Choice::parse("blue"), None);
    }
}
