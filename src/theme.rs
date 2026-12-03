//! Colors come from one small file of tokens, re-read whenever it changes. Point
//! `palette` at anything that writes one; matugen, in the setup this was built on.
//!
//! Depth is worked out from those few colors, so any of them will do: `bg` (the island),
//! `card` (a tile) and `tint` (the tile that leads), each a step of contrast from the
//! last, not a fixed lightening, which vanishes on black and shouts on purple. What can be
//! pressed and what's cut in are veils of ink over those (see `Pen::raised`), and `raised`
//! is that veil over a card, kept here so text is checked against it.
//!
//! A `Look` goes over the tokens before any of that: the glass's tint and frost, and a
//! color from the wallpaper (src/colors.rs) as the surface or accent. The same rules then
//! apply to whatever came out, so text stays readable whichever was chosen.
use crate::settings::{Config, Seed, Tint};
use crate::style::Style;
use std::path::PathBuf;

pub type Rgb = (f64, f64, f64);

const BLACK: Rgb = (0.0, 0.0, 0.0);
const WHITE: Rgb = (1.0, 1.0, 1.0);

/// Text on see-through glass reads at this over the backdrop below, whatever the level.
const GLASS_TEXT: f64 = 4.5;
/// The backdrop that's hardest on it, as blur flattens it: a bright wallpaper under a dark
/// island, a dark one under a light island.
const BACKDROP: (f64, f64) = (0.85, 0.15);
/// How far the accent tint leans a light surface toward the accent, and a dark island toward
/// the accent darkened to TINT_INK.
const TINT_LEAN: f64 = 0.3;
const TINT_LEAN_DARK: f64 = 0.7;
const TINT_INK: f64 = 0.025;

/// The six colors a palette file gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub surface: Rgb,
    pub fg: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub error: Rgb,
}

/// See-through glass, while the island is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub alpha: f64,
    pub veil: f64,
    pub tint: Tint,
}

/// What goes over the tokens: the glass, and a wallpaper color as the surface or accent.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Look {
    pub glass: Option<Glass>,
    pub surface: Option<Rgb>,
    pub accent: Option<Rgb>,
}

impl Look {
    /// The look the config asks for in this style, with the color picked from the wallpaper.
    pub fn of(cfg: &Config, style: Style, picked: Option<Rgb>) -> Look {
        let alpha = cfg.alpha(style);
        let blurred = cfg.blurred(style);
        let glass = (alpha < 1.0 || blurred).then(|| Glass {
            alpha,
            veil: if blurred { cfg.ui.glass.veil() } else { 0.0 },
            tint: cfg.ui.glass_tint,
        });
        let seed = cfg.colors.seed;
        Look { glass, surface: picked.filter(|_| seed != Seed::Accent), accent: picked.filter(|_| seed != Seed::Bar) }
    }
}

/// Above the island, as contrast against it: a card, the leading card.
const CARD: f64 = 1.22;
const TINT: f64 = 1.4;
/// How much ink a control's veil carries, dark and light: `Pen::raised` draws it.
pub const VEIL: (f64, f64) = (0.09, 0.07);
/// A dark island no lighter than this leaves white text 7:1 on the highest step.
const DARKEST_INK_BG: f64 = 0.04;

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub bg: Rgb,
    pub card: Rgb,
    pub tint: Rgb,
    pub raised: Rgb,
    /// The lit rim that separates one step from the next.
    pub edge: Rgb,
    pub dark: bool,
    pub fg: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub error: Rgb,
}

/// `~` is the one bit of shell the config's palette path gets.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => crate::settings::home().join(rest),
        None => path.into(),
    }
}

fn hex(s: &str) -> Option<Rgb> {
    let s = s.trim_start_matches('#');
    let n = |i: usize| Some(u8::from_str_radix(s.get(i..i + 2)?, 16).ok()? as f64 / 255.0);
    Some((n(0)?, n(2)?, n(4)?))
}

fn token(src: &str, key: &str) -> Option<Rgb> {
    let line = src.lines().find(|l| l.split_whitespace().next() == Some(key))?;
    hex(line.split('"').nth(1)?)
}

fn luminance((r, g, b): Rgb) -> f64 {
    let f = |c: f64| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

/// The least mix of `from` toward `to` for which `far` holds, or all the way.
fn until(from: Rgb, to: Rgb, far: impl Fn(Rgb) -> bool) -> Rgb {
    if far(from) {
        return from;
    }
    let (mut short, mut enough) = (0.0, 1.0);
    for _ in 0..16 {
        let t = (short + enough) / 2.0;
        if far(mix(from, to, t)) { enough = t } else { short = t }
    }
    mix(from, to, enough)
}

fn step(from: Rgb, toward: Rgb, ratio: f64) -> Rgb {
    until(from, toward, |c| contrast(c, from) >= ratio)
}

/// Pull `c` toward black or white, whichever all of `on` leaves room for, until it
/// reads at `ratio` on every one of them.
fn readable(c: Rgb, on: &[Rgb], ratio: f64) -> Rgb {
    let worst = |c: Rgb| on.iter().map(|&bg| contrast(c, bg)).fold(f64::MAX, f64::min);
    let to = if worst(WHITE) >= worst(BLACK) { WHITE } else { BLACK };
    until(c, to, |c| worst(c) >= ratio)
}

/// The grey that's as light as `c`.
fn grey(c: Rgb) -> Rgb {
    let l = luminance(c);
    let v = if l <= 0.00304 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (v, v, v)
}

/// The least change to a see-through `bg`, toward black on a dark island and white on a
/// light one, for which `fg` reads at GLASS_TEXT over the hardest backdrop behind `alpha` of it.
fn through_glass(bg: Rgb, fg: Rgb, alpha: f64, dark: bool) -> Rgb {
    let b = if dark { BACKDROP.0 } else { BACKDROP.1 };
    until(bg, if dark { BLACK } else { WHITE }, |c| contrast(fg, mix((b, b, b), c, alpha)) >= GLASS_TEXT)
}

pub fn build(t: &Tokens, look: &Look) -> Palette {
    let Tokens { fg, muted, on_accent, error, .. } = *t;
    let accent = look.accent.unwrap_or(t.accent);
    let mut surface = look.surface.unwrap_or(t.surface);
    let dark = luminance(surface) < 0.5;
    // A color picked for the bar is kept; the tint is for the palette's own surface.
    let tinted = look.glass.filter(|_| look.surface.is_none()).map(|g| g.tint);
    surface = match tinted {
        Some(Tint::Neutral) => grey(surface),
        // In the light, the accent's hue at the surface's lightness, so the steps work as before.
        Some(Tint::Accent) if !dark => {
            let (leaned, l) = (mix(surface, accent, TINT_LEAN), luminance(surface));
            if luminance(leaned) < l { until(leaned, WHITE, |c| luminance(c) >= l) } else { until(leaned, BLACK, |c| luminance(c) <= l) }
        }
        _ => surface,
    };
    let (mut bg, card, tint, edge);
    if dark {
        // Dark palettes sink most of the way to black: the island should read as
        // hardware, tinted just enough to belong to the wallpaper.
        bg = until(mix(surface, BLACK, 0.62), BLACK, |c| luminance(c) <= DARKEST_INK_BG);
        if tinted == Some(Tint::Accent) {
            // That's too dark to carry a hue through glass: lean toward the accent as a dark ink.
            let ink = until(accent, BLACK, |c| luminance(c) <= TINT_INK);
            bg = mix(bg, ink, TINT_LEAN_DARK);
        }
        if let Some(g) = look.glass {
            // Frost is a lift toward white, never past where text keeps 7:1 on every step,
            // and what shows through can't be let wash text out.
            bg = until(mix(bg, WHITE, g.veil), BLACK, |c| luminance(c) <= DARKEST_INK_BG);
            bg = through_glass(bg, readable(fg, &[bg], 7.0), g.alpha, true);
        }
        // The steps climb toward the accent's pale end, so they keep the palette's hue.
        let light = mix(accent, WHITE, 0.6);
        card = step(bg, light, CARD);
        tint = step(bg, mix(accent, WHITE, 0.15), TINT);
        edge = step(bg, light, 2.6);
    } else {
        // In the light there's no room above paper white, so the island steps back instead.
        bg = step(surface, BLACK, 1.12);
        if let Some(g) = look.glass {
            // Only as far as black ink needs: lifted further, the cards would have no room above it.
            bg = through_glass(bg, BLACK, g.alpha, false);
        }
        card = mix(surface, WHITE, 0.5);
        tint = step(card, mix(accent, BLACK, 0.2), 1.16);
        edge = WHITE;
    }
    // Text is checked on a control too, whose veil is the text's own ink: settled in two passes.
    // Through glass, on the backdrop seen through the island as well.
    let veil = if dark { VEIL.0 } else { VEIL.1 };
    let seen = look.glass.map(|g| {
        let b = if dark { BACKDROP.0 } else { BACKDROP.1 };
        mix((b, b, b), bg, g.alpha)
    });
    let mut fg = readable(fg, &[bg, card, tint], 7.0);
    let mut raised = mix(card, fg, veil);
    for _ in 0..2 {
        fg = readable(fg, &[bg, card, tint, raised], 7.0);
        // The way it's already going: away from the island. `through_glass` left room.
        if let Some(seen) = seen {
            fg = until(fg, if dark { WHITE } else { BLACK }, |c| contrast(c, seen) >= GLASS_TEXT);
        }
        raised = mix(card, fg, veil);
    }
    let all = [bg, card, tint, raised];
    let accent = readable(accent, &all, 3.0);
    Palette {
        bg,
        card,
        tint,
        raised,
        edge,
        dark,
        fg,
        muted: readable(muted, &all, 3.8),
        accent,
        on_accent: readable(on_accent, &[accent], 4.5),
        error: readable(error, &all, 3.0),
    }
}

pub fn tokens(src: &str) -> Option<Tokens> {
    let t = |key| token(src, key);
    Some(Tokens { surface: t("surface")?, fg: t("on_surface")?, muted: t("muted")?, accent: t("accent")?,
                  on_accent: t("on_accent")?, error: t("error")? })
}

#[cfg(test)]
pub fn parse(src: &str) -> Option<Palette> {
    Some(build(&tokens(src)?, &Look::default()))
}

/// None on a file that doesn't parse, which is also what a read during a write
/// looks like: the caller keeps the tokens it has.
pub fn reload(path: &str) -> Option<Tokens> {
    tokens(&std::fs::read_to_string(expand(path)).ok()?)
}

pub fn load(path: &str) -> Tokens {
    let fallback = || tokens(&std::fs::read_to_string(expand(path).parent()?.join("../tokens/colors.fallback.toml")).ok()?);
    reload(path).or_else(fallback).unwrap_or(Tokens {
        surface: BLACK, fg: WHITE, muted: (0.6, 0.6, 0.6), accent: (0.56, 0.81, 0.95), on_accent: (0.0, 0.2, 0.3), error: (1.0, 0.7, 0.67),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pal([s, o, a]: [&str; 3]) -> Palette {
        parse(&format!(
            "accent = \"{a}\"\non_accent = \"#003549\"\nsurface = \"{s}\"\non_surface = \"{o}\"\n\
             muted = \"#8a9297\"\nglow = \"#8fcff3aa\"\nerror = \"#ffb4ab\"\n"
        ))
        .unwrap()
    }

    #[test]
    fn real_tokens_parse_and_stay_readable_in_both_modes() {
        for t in [["#0f1417", "#dfe3e7", "#8fcff3"], ["#f6fafe", "#171c1f", "#0a6780"],
                  ["#101010", "#303030", "#202020"]] {
            let p = pal(t);
            assert!(contrast(p.fg, p.bg) >= 7.0);
            assert!(contrast(p.muted, p.bg) >= 3.5);
            assert!(contrast(p.accent, p.bg) >= 3.0);
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
        }
        assert!(luminance(pal(["#0f1417", "#dfe3e7", "#8fcff3"]).bg) < 0.01, "dark stays near black");
        assert!(luminance(pal(["#f6fafe", "#171c1f", "#0a6780"]).bg) > 0.8, "light palette stays light");
    }

    fn looks() -> Vec<Look> {
        use crate::settings::Glass as Level;
        let mut all = vec![Look::default()];
        for level in [Level::Clear, Level::Light, Level::Frosted, Level::Heavy] {
            for tint in [Tint::Neutral, Tint::Accent] {
                all.push(Look { glass: Some(Glass { alpha: level.alpha(), veil: level.veil(), tint }), ..Default::default() });
            }
        }
        all
    }

    /// Any color anyone picks: 216 surfaces, each under 8 accents, solid and at every glass.
    #[test]
    fn every_color_keeps_its_layers_apart_and_its_text_readable() {
        let level = |i: usize| (i % 6) as f64 / 5.0;
        let cube: Vec<Rgb> = (0..216).map(|i| (level(i / 36), level(i / 6), level(i))).collect();
        let grey = (0.5, 0.5, 0.5);
        for look in looks() {
            for &surface in &cube {
                for &accent in cube.iter().step_by(31).chain([&WHITE]) {
                    let t = Tokens { surface, fg: grey, muted: grey, accent, on_accent: grey, error: grey };
                    let p = build(&t, &look);
                    let at = format!("surface {surface:?}, accent {accent:?}, {look:?}");
                    for on in [p.bg, p.card, p.tint, p.raised] {
                        assert!(contrast(p.fg, on) >= 6.9, "text, {at}");
                        assert!(contrast(p.muted, on) >= 3.7, "muted, {at}");
                        assert!(contrast(p.accent, on) >= 2.9, "accent, {at}");
                    }
                    assert!(contrast(p.on_accent, p.accent) >= 4.4, "on accent, {at}");
                    assert!(contrast(p.card, p.bg) >= 1.08, "a card vanished, {at}");
                    assert!(contrast(p.raised, p.card) >= 1.08, "a control vanished, {at}");
                    if let Some(g) = look.glass {
                        let b = if p.dark { BACKDROP.0 } else { BACKDROP.1 };
                        let seen = mix((b, b, b), p.bg, g.alpha);
                        assert!(contrast(p.fg, seen) >= GLASS_TEXT - 0.05, "text through glass, {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn glass_tints_and_frosts_and_a_picked_color_takes_over() {
        let t = tokens("accent = \"#ff4060\"\non_accent = \"#000000\"\nsurface = \"#202830\"\non_surface = \"#e0e0e0\"\n\
                        muted = \"#909090\"\nerror = \"#ffb4ab\"\n").unwrap();
        let glass = |level: crate::settings::Glass, tint| Look {
            glass: Some(Glass { alpha: level.alpha(), veil: level.veil(), tint }), ..Default::default()
        };
        use crate::settings::Glass as L;
        let neutral = build(&t, &glass(L::Light, Tint::Neutral)).bg;
        assert!((neutral.0 - neutral.1).abs() < 1e-9 && (neutral.1 - neutral.2).abs() < 1e-9, "neutral is grey");
        let warm = build(&t, &glass(L::Light, Tint::Accent)).bg;
        assert!(warm.0 > warm.2, "the accent tint leans red: {warm:?}");
        let heavy = build(&t, &glass(L::Heavy, Tint::Neutral)).bg;
        assert!(luminance(heavy) > luminance(neutral), "frost lifts the glass");
        let clear = build(&t, &glass(L::Clear, Tint::Neutral)).bg;
        assert!(luminance(clear) <= luminance(neutral), "clear sinks it so text still reads");
        // The picked color is the surface, and the same rules make it readable.
        let gold = (0.95, 0.8, 0.2);
        let p = build(&t, &Look { surface: Some(gold), ..glass(L::Light, Tint::Neutral) });
        assert!(!p.dark && p.bg.0 > p.bg.2, "a bright pick makes a light, gold island: {:?}", p.bg);
        assert!(contrast(p.fg, p.bg) >= 7.0);
        let p = build(&t, &Look { accent: Some(gold), ..Default::default() });
        assert!(p.dark && p.accent.0 > p.accent.2 && contrast(p.on_accent, p.accent) >= 4.5);
    }

    #[test]
    fn bad_tokens_are_rejected_not_guessed() {
        assert!(parse("surface = \"#zz\"").is_none());
        assert!(parse("").is_none());
    }
}
