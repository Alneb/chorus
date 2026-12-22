//! An accent colour from a cover (TUI.md §Colour; DESIGN-UI.md §6). Pure functions, so every
//! client picks the same colour from the same cover: [`pick`] finds the cover's dominant vivid
//! hue, [`readable`] moves it until it reads as text on the client's background.
//!
//! DESIGN-UI wants the colour computed once per album on the server; until the server stores
//! it, clients compute it here from the cover they already fetched.
//!
//! **Pick:** pixels are binned by hue (24 bins); grey, near-black and near-white pixels don't
//! vote; each bin scores the sum of its pixels' chroma, so a big vivid area beats a small one
//! and a big dull area. The winner is its pixels' mean. A cover with almost no colour (under
//! [`MIN_COLOURFUL`] of its pixels) has no accent: the client keeps its default.
//! (tuna took the single most vivid pixel; one red pixel in a grey cover then won.)
//!
//! **Readable:** saturation is capped (research/06: capped chroma), then lightness moves away
//! from the background until the WCAG contrast reaches [`MIN_CONTRAST`].

use chorus_domain::num::index;

/// An sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The terminal's (or window's) background the accent is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Background {
    #[default]
    Dark,
    Light,
}

impl Background {
    /// A typical background of that kind (terminals rarely report theirs).
    pub const fn reference(self) -> Rgb {
        match self {
            Self::Dark => Rgb(24, 24, 24),
            Self::Light => Rgb(250, 250, 250),
        }
    }
}

/// WCAG AA for normal text.
pub const MIN_CONTRAST: f64 = 4.5;
/// The share of pixels that must be colourful for a cover to have an accent.
pub const MIN_COLOURFUL: f64 = 0.03;
/// Saturation cap (HSL), so the accent never shouts.
const MAX_SATURATION: f64 = 0.75;
const BINS: usize = 24;
const BINS_F: f64 = 24.0;

impl Rgb {
    /// WCAG relative luminance (0–1).
    pub fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.039_28 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }

    /// WCAG contrast ratio (1–21).
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    // h, s, l, r, g, b: the colour-math names.
    #[allow(clippy::many_single_char_names)]
    fn to_hsl(self) -> (f64, f64, f64) {
        let (r, g, b) = (f64::from(self.0) / 255.0, f64::from(self.1) / 255.0, f64::from(self.2) / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = f64::midpoint(max, min);
        let d = max - min;
        if d < f64::EPSILON {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if (max - r).abs() < f64::EPSILON {
            ((g - b) / d).rem_euclid(6.0)
        } else if (max - g).abs() < f64::EPSILON {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h * 60.0, s.clamp(0.0, 1.0), l)
    }

    #[allow(clippy::many_single_char_names)]
    fn from_hsl(h: f64, s: f64, l: f64) -> Self {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp {
            h if h < 1.0 => (c, x, 0.0),
            h if h < 2.0 => (x, c, 0.0),
            h if h < 3.0 => (0.0, c, x),
            h if h < 4.0 => (0.0, x, c),
            h if h < 5.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Self(channel(r + m), channel(g + m), channel(b + m))
    }
}

/// 0–1 to 0–255, rounded and clamped.
fn channel(v: f64) -> u8 {
    // The clamp makes the cast exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let c = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    c
}

/// The cover's dominant vivid colour, or `None` for a cover with (almost) no colour.
pub fn pick(pixels: &[Rgb]) -> Option<Rgb> {
    let mut score = [0.0f64; BINS];
    let mut sum = [(0.0f64, 0.0f64, 0.0f64, 0.0f64); BINS];
    let mut colourful = 0usize;
    for &p in pixels {
        let max = p.0.max(p.1).max(p.2);
        let min = p.0.min(p.1).min(p.2);
        let chroma = f64::from(max - min) / 255.0;
        // Greys, near-black and blown-out pixels don't vote.
        if chroma < 0.15 || max < 40 || min > 235 {
            continue;
        }
        colourful += 1;
        let (h, _, _) = p.to_hsl();
        // `h` is in 0–360, so the bin is in range.
        let bin = index(h / 360.0 * BINS_F).min(BINS - 1);
        score[bin] += chroma;
        let s = &mut sum[bin];
        *s =
            (s.0 + f64::from(p.0) * chroma, s.1 + f64::from(p.1) * chroma, s.2 + f64::from(p.2) * chroma, s.3 + chroma);
    }
    // Lossless for any real image size.
    #[allow(clippy::cast_precision_loss)]
    let share = colourful as f64 / pixels.len().max(1) as f64;
    if share < MIN_COLOURFUL {
        return None;
    }
    let best = (0..BINS).max_by(|a, b| score[*a].total_cmp(&score[*b]))?;
    let (r, g, b, w) = sum[best];
    (w > 0.0).then(|| Rgb(channel(r / w / 255.0), channel(g / w / 255.0), channel(b / w / 255.0)))
}

/// `colour` with its saturation capped and its lightness moved away from `background` until
/// they contrast by at least [`MIN_CONTRAST`] (always reachable: white and black both pass).
pub fn readable(colour: Rgb, background: Background) -> Rgb {
    readable_on(colour, background.reference())
}

fn readable_on(colour: Rgb, bg: Rgb) -> Rgb {
    let (h, s, mut l) = colour.to_hsl();
    let s = s.min(MAX_SATURATION);
    // Where white and black contrast alike.
    let step = if bg.luminance() < 0.18 { 0.02 } else { -0.02 };
    let mut out = Rgb::from_hsl(h, s, l);
    while out.contrast(bg) < MIN_CONTRAST && (0.0..=1.0).contains(&(l + step)) {
        l += step;
        out = Rgb::from_hsl(h, s, l);
    }
    out
}

/// A screen in a cover's colours: solid ones (STYLE.md), made of the theme's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tint {
    pub panel: Rgb,
    /// Reads on `panel`, and `panel` on it.
    pub accent: Rgb,
}

/// How much of the cover's colour goes into the panel at most.
const TINT: f64 = 0.3;
/// The text on a tinted panel keeps this contrast (WCAG AAA): it is read in bed and in the sun.
const TEXT_CONTRAST: f64 = 7.0;

/// The theme's `panel`, on which `ink` is written, with some of the cover's `pick` in it.
pub fn tint(pick: Rgb, panel: Rgb, ink: Rgb) -> Tint {
    let (h, s, l) = pick.to_hsl();
    let pick = Rgb::from_hsl(h, s.min(MAX_SATURATION), l);
    let mix = |a: u8, b: u8, share: f64| channel((f64::from(a) * (1.0 - share) + f64::from(b) * share) / 255.0);
    let mut share = TINT;
    let mut out = panel;
    while share > 0.0 {
        out = Rgb(mix(panel.0, pick.0, share), mix(panel.1, pick.1, share), mix(panel.2, pick.2, share));
        if out.contrast(ink) >= TEXT_CONTRAST {
            break;
        }
        (share, out) = (share - 0.05, panel);
    }
    Tint { panel: out, accent: readable_on(pick, out) }
}

/// What a client shows: the cover's readable accent, if it has one.
pub fn accent(pixels: &[Rgb], background: Background) -> Option<Rgb> {
    pick(pixels).map(|c| readable(c, background))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(n: usize, c: Rgb) -> Vec<Rgb> {
        vec![c; n]
    }

    #[test]
    fn a_big_vivid_area_wins_over_a_small_one_and_greys() {
        let mut px = fill(600, Rgb(128, 128, 128));
        px.extend(fill(300, Rgb(200, 30, 30)));
        px.extend(fill(100, Rgb(30, 30, 220)));
        let c = pick(&px).unwrap();
        assert!(c.0 > 150 && c.1 < 60 && c.2 < 60, "{c:?}");
    }

    #[test]
    fn a_tinted_screen_is_read_as_well_whatever_the_cover() {
        let themes = [(Rgb(26, 16, 10), Rgb(246, 233, 216)), (Rgb(255, 243, 191), Rgb(36, 31, 8))];
        for (panel, ink) in themes {
            for pick in [Rgb(200, 30, 30), Rgb(20, 30, 90), Rgb(250, 240, 60), Rgb(90, 220, 140)] {
                let t = tint(pick, panel, ink);
                assert!(t.panel.contrast(ink) >= TEXT_CONTRAST, "{pick:?} on {panel:?}: {t:?}");
                assert!(t.accent.contrast(t.panel) >= MIN_CONTRAST, "{pick:?} on {panel:?}: {t:?}");
            }
        }
        assert_ne!(tint(Rgb(200, 30, 30), themes[0].0, themes[0].1).panel, themes[0].0);
    }

    #[test]
    fn a_grey_cover_has_no_accent() {
        let mut px = fill(1000, Rgb(90, 90, 95));
        px.extend(fill(10, Rgb(250, 0, 0))); // 1 %: below the threshold
        assert_eq!(pick(&px), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn readable_reaches_the_contrast_floor_on_both_backgrounds() {
        for colour in [Rgb(20, 20, 90), Rgb(120, 0, 0), Rgb(250, 240, 120), Rgb(0, 200, 0)] {
            for bg in [Background::Dark, Background::Light] {
                let out = readable(colour, bg);
                assert!(out.contrast(bg.reference()) >= MIN_CONTRAST, "{colour:?} on {bg:?}: {out:?}");
            }
        }
        // A dark navy is lightened on a dark background, keeping its hue (blue stays largest).
        let navy = readable(Rgb(20, 20, 90), Background::Dark);
        assert!(navy.2 > navy.0 && navy.2 > navy.1 && navy.luminance() > Rgb(20, 20, 90).luminance(), "{navy:?}");
    }

    #[test]
    fn saturation_is_capped() {
        let (_, s, _) = readable(Rgb(255, 0, 0), Background::Dark).to_hsl();
        assert!(s <= MAX_SATURATION + 0.01, "{s}");
    }

    #[test]
    fn hsl_round_trips() {
        for c in [Rgb(12, 200, 99), Rgb(255, 255, 255), Rgb(0, 0, 0), Rgb(130, 40, 220)] {
            let (h, s, l) = c.to_hsl();
            let back = Rgb::from_hsl(h, s, l);
            assert!(
                (i16::from(back.0) - i16::from(c.0)).abs() <= 1
                    && (i16::from(back.1) - i16::from(c.1)).abs() <= 1
                    && (i16::from(back.2) - i16::from(c.2)).abs() <= 1,
                "{c:?} -> {back:?}"
            );
        }
    }
}
