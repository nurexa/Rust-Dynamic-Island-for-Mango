//! The frame's rail and the bar's two ends: what the island hands over when part
//! of the screen's edge can carry it. Both draw from the same lists as the island,
//! so taking a name out of `pill` or `panel` takes it out of here too.
use super::{Ctx, audio, battery, clock, status, workspaces};
use crate::{
    pen::{Action, Pen, Region, Scroll},
    style::RAIL,
    wm,
};
use pango::Weight;

const ICON: f64 = 18.0;
const BUTTON: f64 = 28.0;
const PERSISTENT_TAGS: u32 = 5; // as in the panel, so dots don't jump
const TAG_ICONS: usize = 3;
/// The rail keeps this much for the workspaces however full the tray gets.
const TAGS_ROOM: f64 = 130.0;

struct Button {
    icon: &'static str,
    fill: bool,
    left: Action,
    right: Action,
    scroll: Option<Scroll>,
}

impl Button {
    fn new(icon: &'static str, fill: bool, left: Action) -> Self {
        Button { icon, fill, left, right: Action::None, scroll: None }
    }

    fn draw(&self, p: &mut Pen, x: f64, y: f64) {
        let inset = (BUTTON - ICON) / 2.0;
        // With solid icons, colour is what says it's on.
        let tone = if self.fill { p.pal.accent } else { p.pal.fg };
        p.icon(self.icon, self.fill, ICON, x + inset, y + inset, tone, 1.0);
        let mut r = Region::new((x, y, BUTTON, BUTTON), BUTTON / 2.0, self.left.clone()).right(self.right.clone());
        r.scroll = self.scroll;
        p.regions.push(r);
    }
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|n| n == name)
}

/// Volume, network and Bluetooth: whichever this machine has.
fn state(c: &Ctx) -> Vec<Button> {
    let (m, cfg) = (c.m, c.cfg);
    let mut list = Vec::new();
    if let Some(a) = m.audio.as_ref().filter(|_| has(&cfg.panel, "audio")) {
        let mut b = Button::new(audio::symbol(a.volume, a.muted), a.muted, Action::Mute);
        b.right = Action::Sh(cfg.commands.mixer.clone());
        b.scroll = Some(Scroll::Volume);
        list.push(b);
    }
    if has(&cfg.panel, "status") {
        let open = if has(&cfg.tools, "wifi") { Action::Open("wifi") } else { Action::Sh(cfg.commands.wifi.clone()) };
        let mut b = Button::new(status::net_symbol(&m.net), false, open);
        b.right = Action::Sh(cfg.commands.wifi_alt.clone());
        list.push(b);
    }
    if let Some(bt) = m.bluetooth.as_ref().filter(|_| has(&cfg.panel, "bluetooth")) {
        let icon = if bt.powered { "bluetooth" } else { "bluetooth_disabled" };
        let open = if has(&cfg.tools, "bluetooth") { Action::Open("bluetooth") } else { Action::Bluetooth };
        let mut b = Button::new(icon, bt.powered, open);
        b.right = Action::Bluetooth;
        list.push(b);
    }
    list
}

/// Tray item `i`'s picture, `size` square: its own image, a mask in the text's color, or
/// its title's first letter.
pub(super) fn tray_icon(p: &mut Pen, c: &Ctx, i: usize, x: f64, y: f64, size: f64) {
    let (item, icon) = &c.m.tray[i];
    match icon {
        Some((img, false)) => p.image(img, x, y, size, 1.0),
        Some((mask, true)) => {
            let s = mask.width() as f64 / size;
            mask.set_device_scale(s, s);
            p.set(p.pal.fg, 1.0);
            let _ = p.cr.mask_surface(mask, x, y);
        }
        None => p.letter(&item.title, size, x, y, 1.0),
    }
}

/// One tray icon in a square `slot` wide.
fn tray(p: &mut Pen, c: &Ctx, i: usize, x: f64, y: f64, slot: f64) {
    let size = (slot * 0.64).round();
    let at = (slot - size) / 2.0;
    tray_icon(p, c, i, x + at, y + at, size);
    let item = &c.m.tray[i].0;
    p.regions.push(Region::new((x, y, slot, slot), slot / 3.0, Action::TrayClick(i))
        .right(Action::TrayRight(i)).middle(Action::TrayMiddle(i)).tip(item.title.clone()));
}

/// The slot that stands in for the icons there was no room for: it opens the
/// panel, whose status row has all of them.
fn more(p: &mut Pen, hidden: usize, x: f64, y: f64, slot: f64) {
    let size = (slot * 0.64).round();
    p.icon("keyboard_arrow_down", false, size, x + (slot - size) / 2.0, y + (slot - size) / 2.0, p.pal.fg, 1.0);
    p.regions.push(Region::new((x, y, slot, slot), slot / 3.0, Action::TrayMore).tip(format!("{hidden} more")));
}

/// How many of `n` tray icons get a slot of their own when `slots` fit, and whether
/// the last slot has to be the way to the rest instead.
fn tray_fit(n: usize, slots: usize) -> (usize, bool) {
    if n <= slots { (n, false) } else { (slots.saturating_sub(1), slots > 0) }
}

/// How many of `extras`, in the order they're given up, have to go so that `need`
/// and what's left of them fit in `room`.
fn shed(room: f64, need: f64, extras: &[f64]) -> usize {
    let mut used = need + extras.iter().sum::<f64>();
    extras.iter().take_while(|w| {
        let over = used > room;
        used -= *w;
        over
    }).count()
}

/// An app id as a name: `org.gnome.Nautilus` reads Nautilus.
fn app_name(appid: &str) -> String {
    let tail = appid.rsplit('.').next().unwrap_or(appid).replace(['-', '_'], " ");
    let mut chars = tail.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
}

/// Workspaces as a column in one capsule: a dot when empty, icons when not.
fn tags(p: &mut Pen, c: &Ctx, top: f64, limit: f64) -> f64 {
    let Some(mon) = c.m.monitors.iter().find(|m| m.name == c.mon) else { return top };
    let pal = p.pal;
    let mut rows = Vec::new();
    // Chips 2 in from the well all round, so the well's ring is even and the ends concentric.
    let mut y = top + 2.0;
    for tag in &mon.tags {
        let windows: Vec<&wm::Client> = wm::clients_on(&c.m.clients, &mon.name, tag.index).collect();
        if windows.is_empty() && !tag.is_active && tag.index > PERSISTENT_TAGS {
            continue;
        }
        let n = windows.len().min(TAG_ICONS);
        let h = match (n, tag.is_active) {
            (0, false) => 22.0,
            (0, true) => BUTTON,
            (n, _) => 6.0 + n as f64 * 22.0,
        };
        if y + h + 2.0 > limit {
            break;
        }
        rows.push((tag, windows, y, h));
        y += h + 2.0;
    }
    let Some(last) = rows.last() else { return top };
    let end = last.2 + last.3 + 2.0;
    let x = (RAIL - BUTTON) / 2.0;
    p.well((x - 2.0, top, BUTTON + 4.0, end - top), (BUTTON + 4.0) / 2.0);
    for (tag, windows, y, h) in rows {
        let rect = (x, y, BUTTON, h);
        if tag.is_active {
            p.fill(rect, BUTTON / 2.0, pal.accent, 1.0);
        }
        let tone = match () {
            _ if tag.is_urgent => pal.error,
            _ if tag.is_active => pal.on_accent,
            _ if windows.is_empty() => pal.muted,
            _ => pal.fg,
        };
        p.regions.push(Region::new(rect, BUTTON / 2.0, Action::View { tag: tag.index, mon: c.mon.into() })
            .right(Action::MoveTo(tag.index)));
        if windows.is_empty() {
            let d = if tag.is_active { 8.0 } else { 5.0 };
            p.fill(((RAIL - d) / 2.0, y + (h - d) / 2.0, d, d), d / 2.0, tone, 1.0);
        }
        for (i, win) in windows.iter().take(TAG_ICONS).enumerate() {
            let iy = y + 5.0 + i as f64 * 22.0;
            let tone = if win.is_urgent { pal.error } else { tone };
            p.app(win.appid.as_deref().unwrap_or(""), ICON, (RAIL - ICON) / 2.0, iy, tone, 1.0);
            p.regions.push(Region::new((x + 2.0, iy - 2.0, BUTTON - 4.0, 22.0), 8.0, Action::Focus(win.id))
                .right(Action::MoveTo(tag.index)));
        }
    }
    end
}

/// Down the frame's left side: workspaces, the window in front, tray, time and status.
pub fn rail(p: &mut Pen, c: &Ctx, height: f64) {
    let (pal, cfg) = (p.pal, c.cfg);
    let x = (RAIL - BUTTON) / 2.0;
    let mut top = 0.0;
    if !cfg.tools.is_empty() {
        Button::new("search", false, Action::Cmd("open".into())).draw(p, x, top);
        top += BUTTON + 10.0;
    }

    // From the bottom up, so what's left in the middle is the title's.
    let mut end = height;
    if has(&cfg.tools, "power") {
        end -= BUTTON;
        Button::new("power_settings_new", false, Action::Open("power")).draw(p, x, end);
        end -= 4.0;
    }
    end -= BUTTON;
    Button::new("settings", false, Action::Open("settings")).draw(p, x, end);
    end -= 8.0;
    let state = state(c);
    let batt = c.m.battery.as_ref().filter(|_| has(&cfg.pill, "battery"));
    let group = state.len() as f64 * BUTTON + if batt.is_some() { 40.0 } else { 0.0 };
    if group > 0.0 {
        end -= group + 8.0;
        p.surface((x - 2.0, end, BUTTON + 4.0, group + 8.0), (BUTTON + 4.0) / 2.0, pal.card);
        let mut y = end + 4.0;
        for b in &state {
            b.draw(p, x, y);
            y += BUTTON;
        }
        if let Some(b) = batt {
            let tone = if b.pct <= 15.0 && !b.plugged { pal.error } else { pal.fg };
            p.icon(battery::symbol(b.pct, b.charging), b.charging, ICON, (RAIL - ICON) / 2.0, y + 3.0, tone, 1.0);
            let pct = format!("{:.0}", b.pct);
            let w = p.width(&pct, 10.5, Weight::Semibold);
            p.text(&pct, 10.5, Weight::Semibold, tone, (RAIL - w) / 2.0, y + 30.0, -1.0);
        }
        end -= 10.0;
    }
    if has(&cfg.pill, "clock") {
        let (hours, minutes) = clock::stacked(&cfg.clock);
        end -= 34.0;
        for (i, s) in [hours, minutes].iter().enumerate() {
            let w = p.width(s, 13.0, Weight::Bold);
            p.text(s, 13.0, Weight::Bold, pal.accent, (RAIL - w) / 2.0, end + 8.0 + i as f64 * 17.0, -1.0);
        }
        let mut open = Region::new((x, end - 2.0, BUTTON, 38.0), 10.0, if cfg.sidebar.is_empty() { Action::Pin } else { Action::Sidebar });
        open.right = Action::Pin;
        p.regions.push(open);
        end -= 8.0;
    }
    if has(&cfg.panel, "status") {
        let keep = if has(&cfg.pill, "workspaces") { TAGS_ROOM } else { 12.0 };
        let slots = ((end - top - keep) / BUTTON).max(0.0) as usize;
        let (count, over) = tray_fit(c.m.tray.len(), slots);
        for i in (0..count).rev() {
            end -= BUTTON;
            tray(p, c, i, x, end, BUTTON);
        }
        if over {
            end -= BUTTON;
            more(p, c.m.tray.len() - count, x, end, BUTTON);
        }
    }

    if has(&cfg.pill, "workspaces") {
        top = tags(p, c, top, end - 12.0) + 14.0;
        // The app rather than its title: terminals rewrite titles all day, and each would be a redraw.
        let front = c.m.clients.iter().find(|w| w.is_focused && !w.is_minimized && w.monitor == c.mon);
        if let Some(appid) = front.and_then(|w| w.appid.as_deref()).filter(|_| end - top > 130.0) {
            let name = app_name(appid);
            let room = (end - top - 60.0).min(220.0);
            let w = p.width(&name, 12.0, Weight::Medium).min(room);
            let y = (top + end - w - 26.0) / 2.0;
            p.app(appid, 16.0, (RAIL - 16.0) / 2.0, y, pal.muted, 1.0);
            let _ = p.cr.save();
            p.cr.translate(RAIL / 2.0, y + 26.0);
            p.cr.rotate(std::f64::consts::FRAC_PI_2);
            p.text(&name, 12.0, Weight::Medium, pal.muted, 0.0, 0.0, room);
            let _ = p.cr.restore();
        }
    }
}

/// The two ends of the bar. Its middle, `keep`, is the island's: it paints over
/// that stretch, so nothing here may reach into it.
pub fn bar(p: &mut Pen, c: &Ctx, width: f64, keep: (f64, f64)) {
    let cfg = c.cfg;
    let y = (crate::style::BAR - BUTTON) / 2.0;
    let mut x = 8.0;
    if !cfg.tools.is_empty() {
        Button::new("search", false, Action::Cmd("open".into())).draw(p, x, y);
        x += BUTTON + 6.0;
    }
    if has(&cfg.pill, "workspaces") {
        workspaces::pill(p, c, x);
    }

    let mut end = width - 8.0 - BUTTON;
    if has(&cfg.tools, "power") {
        Button::new("power_settings_new", false, Action::Open("power")).draw(p, end, y);
        end -= BUTTON;
    }
    Button::new("settings", false, Action::Open("settings")).draw(p, end, y);
    end -= BUTTON;
    if cfg.sidebar.is_empty() {
        end += BUTTON;
    } else {
        Button::new("dock_to_right", c.m.sidebar_open, Action::Sidebar).draw(p, end, y);
    }
    for b in state(c).iter().rev() {
        end -= BUTTON;
        b.draw(p, end, y);
    }
    if c.m.battery.is_some() && has(&cfg.pill, "battery") {
        end -= 62.0;
        battery::pill(p, c, end + 6.0);
    }
    if has(&cfg.panel, "status") {
        end -= 6.0;
        let slots = ((end - keep.1 - GAP) / BUTTON).max(0.0) as usize;
        let (count, over) = tray_fit(c.m.tray.len(), slots);
        for i in (0..count).rev() {
            end -= BUTTON;
            tray(p, c, i, end, y, BUTTON);
        }
        if over {
            end -= BUTTON;
            more(p, c.m.tray.len() - count, end, y, BUTTON);
        }
    }
}

const CHIP: f64 = 24.0;
const GAP: f64 = 6.0;

/// A chip: an icon, words or both, on the one control step every chip shares.
/// Returns its width.
fn chip(p: &mut Pen, x: f64, icon: Option<&'static str>, words: &str, most: f64) -> f64 {
    let y = (crate::style::BAR - CHIP) / 2.0;
    let lead = if icon.is_some() { 20.0 } else { 0.0 };
    let words_w = if words.is_empty() { 0.0 } else { p.width(words, 12.0, Weight::Semibold).min(most) };
    let gap = if icon.is_some() && words.is_empty() { -4.0 } else { 0.0 };
    let w = 8.0 + lead + gap + words_w + 8.0;
    p.raised((x, y, w, CHIP), CHIP / 2.0);
    if let Some(name) = icon {
        p.icon(name, true, 16.0, x + 8.0, y + 4.0, p.pal.fg, 1.0);
    }
    if !words.is_empty() {
        p.text(words, 12.0, Weight::Semibold, p.pal.fg, x + 8.0 + lead, y + CHIP / 2.0, most);
    }
    w
}

/// The glass bar's two outer groups: what's in front, and the state of the machine.
/// `keep` is the island's stretch in the middle, as in `bar`.
pub fn glass(p: &mut Pen, c: &Ctx, width: f64, keep: (f64, f64)) {
    let (cfg, m, pal) = (c.cfg, c.m, p.pal);
    let bar = crate::style::BAR;
    let (top, cy) = ((bar - CHIP) / 2.0, bar / 2.0);
    let target = |p: &mut Pen, x: f64, w: f64, left: Action, right: Action| {
        p.regions.push(Region::new((x, top, w, CHIP), CHIP / 2.0, left).right(right));
    };

    let (mut x, limit) = (GAP, keep.0 - GAP);
    if !cfg.tools.is_empty() {
        let w = chip(p, x, Some("search"), "", 0.0);
        target(p, x, w, Action::Cmd("open".into()), Action::Open("settings"));
        x += w + GAP;
    }
    let front = m.clients.iter().find(|w| w.is_focused && !w.is_minimized && w.monitor == c.mon);
    if let Some(win) = front.filter(|_| !cfg.off("title") && limit - x > 90.0) {
        let appid = win.appid.as_deref().unwrap_or("");
        let name = app_name(appid);
        let words = p.width(&name, 12.0, Weight::Semibold).min(150.0_f64.min(limit - x - 36.0));
        let w = 8.0 + 20.0 + words + 8.0;
        p.raised((x, top, w, CHIP), CHIP / 2.0);
        p.app(appid, 16.0, x + 8.0, top + 4.0, pal.fg, 1.0);
        p.text(&name, 12.0, Weight::Semibold, pal.fg, x + 28.0, cy, words + 1.0);
        target(p, x, w, Action::Focus(win.id), Action::None);
        x += w + GAP;
    }
    if let Some(t) = m.media.as_ref().filter(|_| has(&cfg.pill, "media") && limit - x > 70.0) {
        match &m.art_small {
            Some(art) => p.image(art, x + 2.0, cy - 10.0, 20.0, 1.0),
            None => p.icon("music_note", true, 16.0, x + 4.0, cy - 8.0, if t.playing { pal.accent } else { pal.muted }, 1.0),
        }
        let w = p.text(&t.title, 12.0, Weight::Medium, pal.muted, x + 28.0, cy, (limit - x - 28.0).min(220.0));
        let room = (limit - x - 28.0).min(220.0);
        target(p, x, 32.0 + w.min(room), Action::Sh("playerctl play-pause".into()), Action::Sh("playerctl next".into()));
    }

    // From the far end in, so running short of room drops from the middle outwards.
    let (mut end, limit) = (width - GAP, keep.1 + GAP);
    if has(&cfg.tools, "power") {
        end -= CHIP + 8.0;
        let w = chip(p, end, Some("power_settings_new"), "", 0.0);
        target(p, end, w, Action::Open("power"), Action::Open("settings"));
        end -= GAP;
    }
    end -= CHIP + 8.0;
    let w = chip(p, end, Some("settings"), "", 0.0);
    target(p, end, w, Action::Open("settings"), Action::None);
    end -= GAP;
    if has(&cfg.pill, "clock") {
        let now = clock::format(&cfg.clock);
        let w = p.width(&now, 12.0, Weight::Semibold) + 16.0;
        end -= w;
        chip(p, end, None, &now, w);
        target(p, end, w, if cfg.sidebar.is_empty() { Action::Pin } else { Action::Sidebar }, Action::Pin);
        end -= GAP;
    }
    // The tray, all of it, before the extras: the volume's level and the sidebar
    // button (the clock opens the sidebar too) go first when it's short of room.
    let state = state(c);
    let level = m.audio.as_ref().filter(|_| has(&cfg.panel, "audio") && !state.is_empty()).map(|a| format!("{}%", a.volume));
    let level_w = level.as_ref().map_or(0.0, |s| p.width(s, 12.0, Weight::Semibold) + 4.0);
    let pct = m.battery.as_ref().filter(|_| has(&cfg.pill, "battery")).map(|b| format!("{:.0}%", b.pct));
    let batt_w = pct.as_ref().map_or(0.0, |s| p.width(s, 12.0, Weight::Semibold) + 32.0);
    let sidebar_w = if cfg.sidebar.is_empty() { 0.0 } else { BUTTON + GAP };
    let n = if has(&cfg.panel, "status") { m.tray.len() } else { 0 };
    let tray_w = if n == 0 { 0.0 } else { GAP + n as f64 * CHIP };
    let need = batt_w + state.len() as f64 * BUTTON + tray_w;
    let dropped = shed(end - limit, need, &[level_w, sidebar_w]);
    let level = level.filter(|_| dropped < 1);
    if sidebar_w > 0.0 && dropped < 2 && end - BUTTON > limit {
        end -= BUTTON;
        Button::new("dock_to_right", m.sidebar_open, Action::Sidebar).draw(p, end, (bar - BUTTON) / 2.0);
        end -= GAP;
    }
    if let (Some(b), Some(pct)) = (m.battery.as_ref(), pct.filter(|_| end - batt_w > limit)) {
        let w = p.width(&pct, 12.0, Weight::Semibold);
        end -= w + 22.0;
        let tone = if b.pct <= 15.0 && !b.plugged { pal.error } else { pal.fg };
        p.icon(battery::symbol(b.pct, b.charging), b.charging, 16.0, end, cy - 8.0, tone, 1.0);
        p.text(&pct, 12.0, Weight::Semibold, tone, end + 19.0, cy, -1.0);
        end -= 10.0;
    }
    for (i, b) in state.iter().enumerate().rev() {
        // Volume comes first, and says how much.
        let level = level.as_ref().filter(|_| i == 0);
        let w = if level.is_some() { level_w } else { 0.0 };
        if end - BUTTON - w < limit {
            break;
        }
        end -= BUTTON + w;
        b.draw(p, end, (bar - BUTTON) / 2.0);
        if let (Some(level), Some(r)) = (level, p.regions.last_mut()) {
            r.rect.2 += w;
            p.text(level, 12.0, Weight::Semibold, pal.fg, end + BUTTON, cy, -1.0);
        }
    }
    let (count, over) = tray_fit(n, ((end - limit - GAP) / CHIP).max(0.0) as usize);
    let shown = count + usize::from(over);
    if shown > 0 {
        end -= GAP + shown as f64 * CHIP;
        p.well((end, top, shown as f64 * CHIP, CHIP), CHIP / 2.0);
        // The way to the rest leads, as on the bar.
        if over {
            more(p, n - count, end, top, CHIP);
        }
        let first = end + usize::from(over) as f64 * CHIP;
        for i in 0..count {
            tray(p, c, i, first + i as f64 * CHIP, top, CHIP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{shed, tray_fit};

    #[test]
    fn a_tray_that_fits_shows_whole_and_one_that_doesnt_ends_in_a_way_to_the_rest() {
        assert_eq!(tray_fit(3, 8), (3, false));
        assert_eq!(tray_fit(3, 3), (3, false));
        assert_eq!(tray_fit(5, 3), (2, true), "two icons and the slot that opens the other three");
        assert_eq!(tray_fit(2, 1), (0, true));
        assert_eq!(tray_fit(2, 0), (0, false));
        assert_eq!(tray_fit(0, 0), (0, false));
    }

    #[test]
    fn extras_give_way_in_order_until_the_tray_fits() {
        assert_eq!(shed(300.0, 200.0, &[30.0, 34.0]), 0, "room for everything");
        assert_eq!(shed(240.0, 200.0, &[30.0, 34.0]), 1, "the level goes first");
        assert_eq!(shed(210.0, 200.0, &[30.0, 34.0]), 2);
        assert_eq!(shed(100.0, 200.0, &[30.0, 34.0]), 2, "never more than there are");
    }

    #[test]
    fn app_ids_read_as_names() {
        assert_eq!(super::app_name("org.gnome.Nautilus"), "Nautilus");
        assert_eq!(super::app_name("zen-browser"), "Zen browser");
        assert_eq!(super::app_name(""), "");
    }
}
