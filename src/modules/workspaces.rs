//! Workspaces and the windows on them. Two tones, like the old Waybar pills: the
//! active workspace is a solid accent chip with its icons in the accent's
//! contrast color, and everything else sits on the background in plain ink.
use super::{Ctx, MAX_COMPACT_W, PAD, PILL_H};
use crate::{
    Model,
    pen::{Action, Pen, Region},
    style::Style,
    wm,
};
use pango::Weight;

const PERSISTENT_TAGS: u32 = 5; // always shown in the panel, so chips don't jump

fn tags_with_windows<'a>(m: &'a Model, mon: &'a wm::Monitor) -> impl Iterator<Item = (&'a wm::Tag, Vec<&'a wm::Client>)> {
    mon.tags.iter().map(|t| (t, wm::clients_on(&m.clients, &mon.name, t.index).collect()))
}


/// Chips are this tall, on whole pixels in the pill: 3 above and below.
const CHIP_H: f64 = 26.0;
/// An icon's slot, and the icon in it.
const SLOT: f64 = 22.0;
const ICON: f64 = 18.0;

/// What the focused window's icon gets under it: a short bar, centred on whole pixels.
fn focus_mark(p: &Pen, icon_x: f64, icon: f64, y: f64, c: crate::theme::Rgb) {
    let w = 6.0;
    p.fill((p.snap(icon_x + (icon - w) / 2.0), p.snap(y), w, 2.0), 1.0, c, 1.0);
}

pub fn pill(p: &mut Pen, c: &Ctx, x: f64) -> f64 {
    let Some(monitor) = c.m.monitors.iter().find(|m| m.name == c.mon) else { return x };
    let pal = p.pal;
    let cy = PILL_H / 2.0;
    let top = ((PILL_H - CHIP_H) / 2.0).round();
    // On glass they sit in a well of their own, like a segmented control: every chip keeps
    // its padding, so the leading one fills the well's end exactly, ring for ring.
    let well = c.m.style == Style::Glass;
    let gap = if well { 0.0 } else { 5.0 };
    let total = c.m.clients.iter().filter(|w| w.monitor == c.mon && !w.is_minimized).count();
    let max_icons = if total > 12 { 2 } else if total > 7 { 3 } else { 5 };
    // Laid out first, so the well can go under all of them.
    let mut chips = Vec::new();
    let mut end = x;
    for (tag, windows) in tags_with_windows(c.m, monitor) {
        if windows.is_empty() && !tag.is_active {
            continue;
        }
        let label = (tag.index % 10).to_string();
        let digit = p.width(&label, 12.5, Weight::Bold);
        let shown = windows.len().min(max_icons);
        let extra = windows.len() - shown;
        let more = (extra > 0).then(|| format!("+{extra}"));
        let more_w = more.as_ref().map_or(0.0, |s| p.width(s, 11.0, Weight::Medium) + 2.0);
        // Elsewhere only the active chip shows its padding: the rest keep little, so the row
        // looks as wide as it is and the pill stays centred on it.
        let pad = if tag.is_active || well { 8.0 } else { 3.0 };
        let icons = if shown > 0 { 5.0 + shown as f64 * SLOT - (SLOT - ICON) } else { 0.0 };
        let w = (pad + digit + icons + more_w + pad).round();
        let at = if chips.is_empty() { x } else { end + gap };
        if at + w + 90.0 > MAX_COMPACT_W {
            break;
        }
        end = at + w;
        chips.push((at, w, pad, tag, windows, label, digit, shown, more));
    }
    if chips.is_empty() {
        return x;
    }
    if well {
        p.well((p.snap(x), top, p.snap(end) - p.snap(x), CHIP_H), CHIP_H / 2.0);
    }
    for (at, w, pad, tag, windows, label, digit, shown, more) in chips {
        let rect = (p.snap(at), top, p.snap(at + w) - p.snap(at), CHIP_H);
        let at = rect.0;
        if tag.is_active {
            // Flat: a rim on it would be a ring inside the well's.
            p.fill(rect, CHIP_H / 2.0, pal.accent, 1.0);
        }
        let (digit_c, icon_c) = match () {
            _ if tag.is_urgent => (pal.error, pal.error),
            _ if tag.is_active => (pal.on_accent, pal.on_accent),
            _ => (pal.muted, pal.fg),
        };
        p.text(&label, 12.5, Weight::Bold, digit_c, at + pad, cy, -1.0);
        p.regions.push(Region::new(rect, CHIP_H / 2.0, Action::View { tag: tag.index, mon: c.mon.into() })
            .right(Action::MoveTo(tag.index)));
        let mut ix = p.snap(at + pad + digit + 5.0);
        let icon_y = cy - ICON / 2.0;
        for win in windows.iter().take(shown) {
            let tone = if win.is_urgent { pal.error } else { icon_c };
            p.app(win.appid.as_deref().unwrap_or(""), ICON, ix, icon_y, tone, 1.0);
            if win.is_focused {
                focus_mark(p, ix, ICON, icon_y + ICON + 1.0, icon_c);
            }
            p.regions.push(Region::new((ix - 2.0, top, SLOT, CHIP_H), 7.0, Action::Focus(win.id))
                .right(Action::MoveTo(tag.index))
                .tip(win.title.clone().or_else(|| win.appid.clone()).unwrap_or_default()));
            ix += SLOT;
        }
        if let Some(s) = more {
            let from = if shown > 0 { ix - (SLOT - ICON) + 2.0 } else { at + pad + digit + 4.0 };
            p.text(&s, 11.0, Weight::Medium, digit_c, from, cy, -1.0);
        }
    }
    end
}

fn chips(p: &mut Pen, c: &Ctx, mon: &wm::Monitor, mut y: f64) -> f64 {
    let pal = p.pal;
    let (left, right) = (PAD, p.w - PAD);
    let h = 36.0;
    let mut x = left;
    for (tag, windows) in tags_with_windows(c.m, mon) {
        if windows.is_empty() && !tag.is_active && tag.index > PERSISTENT_TAGS {
            continue;
        }
        let label = (tag.index % 10).to_string();
        let digit = p.width(&label, 13.0, Weight::Bold);
        let shown = windows.len().min(6);
        let w = if windows.is_empty() { 36.0 } else { 12.0 + digit + 8.0 + shown as f64 * 26.0 + 8.0 };
        if x + w > right && x > left {
            x = left;
            y += h + 6.0;
        }
        let rect = (p.snap(x), p.snap(y), p.snap(x + w) - p.snap(x), h);
        let lead = tag.is_active && mon.active;
        // Flat, like every chip: a lit rim round one in a card reads as a stray border.
        if lead {
            p.fill(rect, 13.0, pal.accent, 1.0);
        } else if tag.is_active {
            p.fill(rect, 13.0, pal.tint, p.solid);
        } else if !windows.is_empty() {
            p.raised(rect, 13.0);
        }
        let (cx, y) = (rect.0, rect.1);
        let (digit_c, icon_c) = match () {
            _ if tag.is_urgent => (pal.error, pal.error),
            _ if lead => (pal.on_accent, pal.on_accent),
            _ if tag.is_active => (pal.fg, pal.fg),
            _ if windows.is_empty() => (pal.muted, pal.muted),
            _ => (pal.muted, pal.fg),
        };
        let digit_x = if windows.is_empty() { cx + (rect.2 - digit) / 2.0 } else { cx + 12.0 };
        p.text(&label, 13.0, Weight::Bold, digit_c, digit_x, y + h / 2.0, -1.0);
        p.regions.push(Region::new(rect, 13.0, Action::View { tag: tag.index, mon: mon.name.clone() })
            .right(Action::MoveTo(tag.index)).tip(format!("Workspace {label}")));
        let mut ix = p.snap(cx + 12.0 + digit + 8.0);
        for win in windows.iter().take(shown) {
            let tone = if win.is_urgent { pal.error } else { icon_c };
            p.app(win.appid.as_deref().unwrap_or(""), 20.0, ix, y + 8.0, tone, 1.0);
            if win.is_focused {
                focus_mark(p, ix, 20.0, y + 30.0, icon_c);
            }
            p.regions.push(Region::new((ix - 3.0, y + 3.0, 26.0, h - 6.0), 8.0, Action::Focus(win.id))
                .right(Action::MoveTo(tag.index))
                .tip(win.title.clone().or_else(|| win.appid.clone()).unwrap_or_default()));
            ix += 26.0;
        }
        x += w + 6.0;
    }
    y + h
}

pub fn panel(p: &mut Pen, c: &Ctx, mut y: f64) -> f64 {
    let pal = p.pal;
    for mon in &c.m.monitors {
        let cy = y + 7.0;
        let mut x = PAD;
        if mon.active {
            p.fill((x + 1.0, cy - 3.0, 6.0, 6.0), 3.0, pal.accent, 1.0);
            x += 13.0;
        }
        let w = p.text(&mon.name, 11.0, Weight::Semibold, pal.muted, x, cy, -1.0);
        p.text(&mon.layout_symbol, 11.0, Weight::Medium, pal.muted, x + w + 8.0, cy, -1.0);
        y = chips(p, c, mon, y + 20.0) + 14.0;
    }
    y
}
