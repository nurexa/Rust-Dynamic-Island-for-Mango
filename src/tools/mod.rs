//! Palette tools: everything that used to be rofi, wlogout and friends. A tool is
//! a function that lists items, one file each, with a line in `TOOLS`. Lists are
//! built on a worker thread when a tool opens and dropped when it closes, so a tool
//! costs nothing until you use it. Choose them with `tools` in config.toml, or leave
//! them out of the build entirely with Cargo features.
use crate::{Msg, Tx, settings::Config, wm};
use std::{
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
};

#[cfg(feature = "apps")]
pub mod apps;
#[cfg(feature = "bluetooth")]
mod bluetooth;
#[cfg(feature = "calc")]
pub mod calc;
#[cfg(feature = "files")]
mod files;
#[cfg(feature = "clipboard")]
mod clipboard;
#[cfg(feature = "power")]
mod power;
#[cfg(feature = "run")]
mod run;
pub mod settings;
#[cfg(feature = "screenshot")]
pub mod screenshot;
#[cfg(feature = "wallpaper")]
mod wallpaper;
#[cfg(feature = "wifi")]
pub mod wifi;
#[cfg(feature = "windows")]
mod windows;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    None,
    /// One-color Nerd Font glyph.
    Glyph(String),
    /// Name from an icon theme, or a path, as in a `.desktop` file's Icon=.
    Named(String),
    /// An image file, such as a wallpaper thumbnail.
    Image(PathBuf),
}

/// What happens when an item is chosen.
// Equality is only for tests, and `Load` compares by address, which is fine there.
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Sh(String),
    /// A desktop app: `id` feeds launch counts, so favourites rise to the top.
    Launch { id: String, cmd: String },
    Focus(u64),
    Quit,
    /// Asks for a second Enter first, showing this text on the row.
    Confirm(String, Box<Act>),
    /// Shows a text field, then runs the action with what was typed.
    Ask { label: String, password: bool, then: Then },
    /// Hands the text back to whoever called `island dmenu`.
    Reply(String),
    /// Run a tool's own code on a worker thread.
    Task(Task),
    /// Expands into a nested list; Esc or `Back` returns to the one it came from.
    Open(Vec<Item>),
    Back,
    /// Like `Open`, for a list that takes a while to build (a Bluetooth scan): it's
    /// built on a worker the way a tool's own list is, and shows loading meanwhile.
    Load(fn(&Ctx) -> Vec<Item>),
    /// A change to config.toml. The list stays open, showing it.
    Edit(Edit),
    /// A text field holding `value`, for a setting. Esc leaves it as it was.
    Type { label: String, value: String, field: Field },
}

/// What a button in Settings saves.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub changes: Vec<crate::config_edit::Change>,
    /// Pages to step back out of once it's saved.
    pub up: usize,
}

/// Where typed text goes in config.toml, and what it has to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: Vec<String>,
    pub input: Input,
    pub up: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Text,
    Number { min: f64, max: f64, whole: bool },
    /// A file that has to read as a palette.
    Palette,
    /// Keys, with commas between.
    Chords,
    /// `app id = icon`
    Pair,
    /// The name of a new `[[custom]]` or `[[tool]]`, which goes at this index.
    New { at: usize },
}

/// What a row shows at its right end.
#[derive(Clone, Debug, PartialEq)]
pub enum Tail {
    None,
    Switch(bool),
    Value(String),
    /// One of the island's icons in a value's chip: `check` for the chosen one, `add`.
    Mark(&'static str),
    /// Opens a page.
    More,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    #[cfg(feature = "wifi")]
    Wifi(wifi::Step),
    Setting(Field),
}

impl Then {
    /// What a text field leads to when it isn't the last: another field, or a list.
    #[cfg_attr(not(feature = "wifi"), allow(unused_variables))]
    pub fn next(&self, text: &str) -> Option<Act> {
        match self {
            #[cfg(feature = "wifi")]
            Then::Wifi(step) => step.next(text),
            Then::Setting(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    #[cfg(feature = "clipboard")]
    Copy(String),
    #[cfg(feature = "screenshot")]
    Shot(screenshot::Kind),
    #[cfg(feature = "wifi")]
    Wifi(wifi::Pick),
    #[cfg(feature = "bluetooth")]
    Bluetooth(bluetooth::Pick),
    /// Exists so this enum isn't empty when every tool is compiled out.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub sub: String,
    pub icon: Icon,
    pub act: Act,
    /// Added to the match score: how launch counts lift favourites.
    pub boost: i32,
    pub tail: Tail,
    /// From further in: only there once something's typed.
    pub deep: bool,
}

impl Item {
    pub fn new(title: impl Into<String>, icon: Icon, act: Act) -> Self {
        Item { title: title.into(), sub: String::new(), icon, act, boost: 0, tail: Tail::None, deep: false }
    }

    pub fn tail(mut self, tail: Tail) -> Self {
        self.tail = tail;
        self
    }

    pub fn deep(mut self) -> Self {
        self.deep = true;
        self
    }

    pub fn sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = sub.into();
        self
    }
}

/// What a tool's list function can read. Owned, because it runs on a worker.
#[cfg_attr(not(feature = "windows"), allow(dead_code))]
pub struct Ctx {
    pub cfg: Config,
    pub style: crate::style::Style,
    pub clients: Vec<wm::Client>,
    /// What's typed, for live tools that search as you type.
    pub query: String,
}

pub struct Tool {
    pub name: &'static str,
    pub glyph: &'static str,
    pub hint: &'static str,
    pub list: fn(&Ctx) -> Vec<Item>,
    /// Lets Enter act on what was typed when nothing in the list matches.
    pub typed: Option<fn(&str) -> Act>,
    /// Lists again on every keystroke instead of filtering one list.
    pub live: bool,
}

pub const TOOLS: &[Tool] = &[
    #[cfg(feature = "apps")]
    Tool { name: "apps", glyph: "apps", hint: "Search apps", list: apps::list, typed: None, live: false },
    #[cfg(feature = "run")]
    Tool { name: "run", glyph: "terminal", hint: "Run a command", list: run::list, typed: Some(run::typed), live: false },
    #[cfg(feature = "files")]
    Tool { name: "files", glyph: "description", hint: "Search files", list: files::list, typed: None, live: true },
    #[cfg(feature = "windows")]
    Tool { name: "windows", glyph: "web_asset", hint: "Switch to a window", list: windows::list, typed: None, live: false },
    #[cfg(feature = "clipboard")]
    Tool { name: "clipboard", glyph: "content_paste", hint: "Search clipboard history", list: clipboard::list, typed: None, live: false },
    #[cfg(feature = "screenshot")]
    Tool { name: "screenshot", glyph: "screenshot_monitor", hint: "Capture the screen", list: screenshot::list, typed: None, live: false },
    #[cfg(feature = "wifi")]
    Tool { name: "wifi", glyph: "wifi", hint: "Choose a network", list: wifi::list, typed: None, live: false },
    #[cfg(feature = "bluetooth")]
    Tool { name: "bluetooth", glyph: "bluetooth", hint: "Connect a Bluetooth device", list: bluetooth::list, typed: None, live: false },
    #[cfg(feature = "wallpaper")]
    Tool { name: "wallpaper", glyph: "image", hint: "Choose a wallpaper", list: wallpaper::list, typed: None, live: false },
    #[cfg(feature = "power")]
    Tool { name: "power", glyph: "power_settings_new", hint: "Lock, log out or shut down", list: power::list, typed: None, live: false },
    Tool { name: "settings", glyph: "settings", hint: "Change the island", list: settings::list, typed: None, live: false },
];

/// A tool in the palette: built in, or a pair of shell commands from `[[tool]]`.
#[derive(Clone, Debug)]
pub enum Entry {
    Builtin(usize),
    Script(crate::settings::ScriptTool),
    /// `island dmenu`: its items came in on the socket.
    Dmenu(String),
}

impl Entry {
    pub fn name(&self) -> &str {
        match self {
            Entry::Builtin(i) => TOOLS[*i].name,
            Entry::Script(s) => &s.name,
            Entry::Dmenu(_) => "dmenu",
        }
    }

    pub fn glyph(&self) -> &str {
        match self {
            Entry::Builtin(i) => TOOLS[*i].glyph,
            Entry::Script(s) => &s.glyph,
            Entry::Dmenu(_) => "search",
        }
    }

    pub fn hint(&self) -> String {
        match self {
            Entry::Builtin(i) => TOOLS[*i].hint.to_owned(),
            Entry::Script(s) => s.hint.clone().unwrap_or_else(|| format!("Search {}", s.name)),
            Entry::Dmenu(prompt) => prompt.clone(),
        }
    }

    pub fn live(&self) -> bool {
        matches!(self, Entry::Builtin(i) if TOOLS[*i].live)
    }

    /// The main search also answers sums, conversions and web searches.
    pub fn instant(&self) -> bool {
        matches!(self, Entry::Builtin(i) if TOOLS[*i].name == "apps")
    }

    pub fn typed(&self) -> Option<fn(&str) -> Act> {
        match self {
            Entry::Builtin(i) => TOOLS[*i].typed,
            _ => None,
        }
    }
}

/// A built-in tool by name, whether or not it is one of the tabs.
pub fn builtin(name: &str) -> Option<Entry> {
    TOOLS.iter().position(|t| t.name == name).map(Entry::Builtin)
}

/// The palette's tabs, in the order config.toml gives. Tools compiled out or
/// missing their dependencies simply don't appear.
pub fn enabled(cfg: &Config) -> Vec<Entry> {
    let mut tabs: Vec<Entry> = cfg.tools.iter().filter_map(|name| {
        let builtin = TOOLS.iter().position(|t| t.name == name).map(Entry::Builtin);
        builtin.or_else(|| cfg.tool.iter().find(|t| t.name == *name).cloned().map(Entry::Script))
    }).filter(|e| usable(e, cfg)).collect();
    // Wherever there are tabs, the last one is how to change them.
    if !tabs.is_empty() && !tabs.iter().any(|e| e.name() == "settings") {
        tabs.extend(builtin("settings"));
    }
    tabs
}

fn usable(entry: &Entry, cfg: &Config) -> bool {
    match entry.name() {
        "clipboard" => on_path("cliphist") && on_path("wl-copy"),
        "screenshot" => on_path("grim"),
        "wifi" => on_path("nmcli"),
        "bluetooth" => std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|mut d| d.next().is_some()),
        "wallpaper" => !cfg.wallpaper.dir.is_empty(),
        #[cfg(feature = "files")]
        "files" => files::usable(),
        _ => true,
    }
}

pub fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

/// Single-quote for `sh`, so filenames and script output can't become commands.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Lines from a `[[tool]]` script, each running `run` with `{}` as that line.
fn script_items(tool: &crate::settings::ScriptTool) -> Vec<Item> {
    let Ok(out) = Command::new("sh").arg("-c").arg(&tool.list).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty()).map(|line| {
        Item::new(line, Icon::None, Act::Sh(tool.run.replace("{}", &quote(line))))
    }).collect()
}

/// Build a tool's list on a worker and post it back, tagged so a slow list from a
/// tool you've since left can't replace the one you're looking at.
pub fn load(entry: &Entry, generation: u64, ctx: Ctx, tx: Tx) {
    let entry = entry.clone();
    thread::spawn(move || {
        let items = match &entry {
            Entry::Builtin(i) => (TOOLS[*i].list)(&ctx),
            Entry::Script(s) => script_items(s),
            Entry::Dmenu(_) => return,
        };
        let _ = tx.send(Msg::Items(generation, items));
    });
}

/// The list behind an `Act::Load`, posted back the same way.
pub fn load_with(list: fn(&Ctx) -> Vec<Item>, generation: u64, ctx: Ctx, tx: Tx) {
    thread::spawn(move || drop(tx.send(Msg::Items(generation, list(&ctx)))));
}

/// In its own session, so apps outlive the island and ignore its signals.
pub fn spawn_detached(cmd: &str) {
    let child = Command::new("sh").arg("-c").arg(cmd).stdin(Stdio::null())
        .stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    if let Ok(mut child) = child {
        thread::spawn(move || child.wait());
    }
}

/// Hand a note of our own to whichever notification daemon is running instead.
pub fn spawn_note(note: &crate::notify::Note) {
    let child = Command::new("notify-send").arg("-a").arg(&note.app).arg(&note.title).arg(&note.body)
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = child {
        thread::spawn(move || child.wait());
    }
}

/// Work chosen from a list. Always off the UI thread: these wait on other programs.
pub fn run_task(task: Task, ctx: Ctx, tx: Tx) {
    thread::spawn(move || match task {
        #[cfg(feature = "clipboard")]
        Task::Copy(line) => clipboard::copy(&line),
        #[cfg(feature = "screenshot")]
        Task::Shot(kind) => screenshot::take(kind, &ctx, &tx),
        #[cfg(feature = "wifi")]
        Task::Wifi(pick) => wifi::connect(pick, &tx),
        #[cfg(feature = "bluetooth")]
        Task::Bluetooth(pick) => bluetooth::run(pick, &tx),
        Task::Nothing => {}
    });
    #[cfg(not(feature = "screenshot"))]
    let _ = ctx;
    #[cfg(not(any(feature = "screenshot", feature = "wifi", feature = "bluetooth")))]
    let _ = tx;
}

#[cfg(feature = "wifi")]
pub fn run_then(then: Then, text: String, tx: Tx) {
    match then {
        #[cfg(feature = "wifi")]
        Then::Wifi(step) => {
            thread::spawn(move || wifi::finish(step, &text, &tx));
        }
        Then::Setting(_) => drop((text, tx)), // saved on the UI thread, where the config is
    }
}

/// Screenshot kind from `island shot <kind>`.
#[cfg(feature = "screenshot")]
pub fn shot_task(kind: &str) -> Option<Task> {
    screenshot::Kind::parse(kind).map(Task::Shot)
}

#[cfg(not(feature = "screenshot"))]
pub fn shot_task(_: &str) -> Option<Task> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_keeps_hostile_filenames_out_of_the_shell() {
        let name = "a'; rm -rf ~; '.png";
        let out = Command::new("sh").arg("-c").arg(format!("printf %s {}", quote(name))).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), name);
    }

    #[test]
    fn config_decides_which_tools_appear_and_in_what_order() {
        let mut cfg = Config::default();
        cfg.tools = vec!["power".into(), "nonsense".into(), "run".into()];
        let names: Vec<String> = enabled(&cfg).iter().map(|e| e.name().to_owned()).collect();
        assert_eq!(names, ["power", "run", "settings"], "and the way to change them comes last");
    }
}
