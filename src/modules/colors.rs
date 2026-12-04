//! The wallpaper's colors: the swatches read from it with the pick ringed, a chip per
//! algorithm showing what it would take, and what the pick becomes. A chip does what
//! `island set colors …`, `island set seed …` and `island set tint …` do. Its being on the panel is what reads
//! the wallpaper while `algorithm` is "palette"; take it off and nothing does.
use super::{Ctx, PAD};
use crate::{
    pen::{Action, Pen, Region},
    settings::{Algorithm, Seed, Tint},
    theme::Rgb,
};
use pango::Weight;
use std::f64::consts::TAU;

const H: f64 = 26.0;
const GAP: f64 = 6.0;
const DOT: f64 = 14.0;

const ALGORITHMS: &[(&str, Algorithm, &str, &str)] = &[
    ("Palette", Algorithm::Palette, "palette", "The palette file's colors, as they are"),
    ("Dominant", Algorithm::Dominant, "dominant", "The color there's most of"),
    ("Vibrant", Algorithm::Vibrant, "vibrant", "The most saturated color there's a fair amount of"),
    ("Brightest", Algorithm::Brightest, "brightest", "The lightest, most colorful one"),
    ("Muted", Algorithm::Muted, "muted", "The most common soft color"),
];
const TINTS: &[(&str, Tint, &str, &str)] = &[
    ("Neutral", Tint::Neutral, "neutral", "Grey glass"),
    ("Accent", Tint::Accent, "accent", "Glass leaning toward the accent"),
    ("Fill", Tint::Fill, "fill", "The whole bar in the accent, its text in the accent's ink"),
];
const SEEDS: &[(&str, Seed, &str, &str)] = &[
    ("Bar", Seed::Bar, "bar", "The island's and the bar's background"),
    ("Accent", Seed::Accent, "accent", "Highlights, sliders and what's on"),
    ("Both", Seed::Both, "both", "Background and accent"),
];

fn dot(p: &Pen, c: Rgb, cx: f64, cy: f64, r: f64) {
    p.cr.arc(cx, cy, r, 0.0, TAU);
    p.cr.set_source_rgb(c.0, c.1, c.2);
    let _ = p.cr.fill();
}

/// Room for a dot before the label, when a chip has one.
fn lead(swatch: Option<Rgb>) -> f64 {
    if swatch.is_some() { 13.0 } else { 0.0 }
}

/// A chip `w` wide, with a dot of the color it stands for.
#[allow(clippy::too_many_arguments)]
fn chip(p: &mut Pen, label: &str, swatch: Option<Rgb>, on: bool, cmd: String, tip: &str, (x, y): (f64, f64), w: f64) {
    let pal = p.pal;
    let lead = lead(swatch);
    let r = (x, y, w, H);
    // As every chip that's on: solid accent and its own ink, which theme.rs checks; a tint of
    // the accent with accent text on it is checked nowhere, and vanishes on some palettes.
    if on {
        p.fill(r, H / 2.0, pal.accent, 1.0);
    } else {
        p.raised(r, H / 2.0);
    }
    if let Some(c) = swatch {
        dot(p, c, x + 13.0, y + H / 2.0, 4.5);
    }
    p.text(label, 12.0, Weight::Medium, if on { pal.on_accent } else { pal.fg }, x + 9.0 + lead, y + H / 2.0, -1.0);
    p.regions.push(Region::new(r, H / 2.0, Action::Cmd(cmd)).tip(tip));
}

/// A labelled row of chips, wrapping when they run out of room. Returns the next y.
fn row<T: Copy + PartialEq>(p: &mut Pen, label: &str, y: f64, chips: &[(&str, T, &str, &str)], now: T, key: &str,
                            swatch: impl Fn(T) -> Option<Rgb>) -> f64 {
    let pal = p.pal;
    p.text(label, 12.0, Weight::Medium, pal.muted, PAD, y + H / 2.0, -1.0);
    let (start, end) = (PAD + 62.0, p.w - PAD);
    let (mut x, mut y) = (start, y);
    for &(text, value, word, tip) in chips {
        let s = swatch(value);
        let w = p.width(text, 12.0, Weight::Medium) + 18.0 + lead(s);
        if x > start && x + w > end {
            (x, y) = (start, y + H + 4.0);
        }
        chip(p, text, s, value == now, format!("set {key} {word}"), tip, (x, y), w);
        x += w + GAP;
    }
    y + H + 4.0
}

pub fn panel(p: &mut Pen, c: &Ctx, y: f64) -> f64 {
    let pal = p.pal;
    let now = c.cfg.colors.algorithm;
    let found = c.m.colors.as_ref();
    let picked = found.and_then(|f| f.pick(now));
    let cy = y + H / 2.0;
    p.text("Wallpaper colors", 12.5, Weight::Semibold, pal.fg, PAD, cy, 160.0);
    match found.map(|f| &f.swatches[..]) {
        Some([]) => {
            p.right("Can't read this wallpaper", 12.0, Weight::Medium, pal.muted, p.w - PAD, cy);
        }
        Some(swatches) => {
            // Most of the wallpaper on the left, the pick ringed.
            let mut x = p.w - PAD - swatches.len() as f64 * (DOT + 4.0) + 4.0;
            for s in swatches {
                let (cx, r) = (x + DOT / 2.0, DOT / 2.0);
                dot(p, s.rgb, cx, cy, r);
                if picked == Some(s.rgb) {
                    p.cr.arc(cx, cy, r + 2.5, 0.0, TAU);
                    p.cr.set_source_rgb(pal.fg.0, pal.fg.1, pal.fg.2);
                    p.cr.set_line_width(1.5);
                    let _ = p.cr.stroke();
                }
                let tip = format!("#{:02x}{:02x}{:02x} · {:.0}% of it", (s.rgb.0 * 255.0).round() as u8,
                                  (s.rgb.1 * 255.0).round() as u8, (s.rgb.2 * 255.0).round() as u8, s.share * 100.0);
                p.regions.push(Region::new((x, cy - DOT / 2.0, DOT, DOT), DOT / 2.0, Action::None).tip(&tip));
                x += DOT + 4.0;
            }
        }
        None => {
            let w = p.right("No wallpaper read yet", 12.0, Weight::Medium, pal.muted, p.w - PAD, cy);
            p.regions.push(Region::new((p.w - PAD - w, y, w, H), 6.0, Action::None)
                .tip("wall tells the island on each change; or run island wall <image>"));
        }
    }
    let y = y + H + 8.0;
    let y = row(p, "Pick", y, ALGORITHMS, now, "colors", |a| found.and_then(|f| f.pick(a)));
    let y = row(p, "Use for", y, SEEDS, c.cfg.colors.seed, "seed", |_| None);
    row(p, "Tint", y, TINTS, c.cfg.ui.glass_tint, "tint", |_| None) + 6.0
}
