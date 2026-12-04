//! Wi-Fi through nmcli: list networks, connect, ask for a password when needed, or a
//! username and password on 802.1X (WPA-Enterprise, eduroam). Hidden networks,
//! disconnecting and forgetting saved ones too.
use super::{Act, Ctx, Icon, Item, Tail, Task, Then};
use crate::{Msg, Tx, notify::{Note, NoteImage}};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

/// How an enterprise network checks who you are. Both with MSCHAPv2 inside, as eduroam does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eap {
    Peap,
    Ttls,
}

impl Eap {
    fn nm(self) -> &'static str {
        match self {
            Eap::Peap => "peap",
            Eap::Ttls => "ttls",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Security {
    Open,
    /// WPA/WPA2 Personal.
    Password,
    Enterprise(Eap),
}

/// A network that needs a profile made for it: what `nmcli device wifi connect`
/// can't do on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub hidden: bool,
    pub security: Security,
    pub identity: String,
}

/// A text field partway through joining.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A network nmcli can join by itself, given its password.
    Password(String),
    /// A hidden network's name; how it's secured comes next.
    Name,
    /// An enterprise network's username; its password comes next.
    Identity(Network),
    /// The password for a network that needs a profile.
    Secret(Network),
}

impl Step {
    /// What the field leads to, if it isn't the last one.
    pub fn next(&self, text: &str) -> Option<Act> {
        match self {
            Step::Name if !text.is_empty() => Some(Act::Open(securities(text))),
            Step::Identity(net) if !text.is_empty() => Some(ask_secret(Network { identity: text.to_owned(), ..net.clone() })),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Join(String),
    Radio(bool),
    /// A hidden network with no password.
    Add(Network),
    /// A saved connection's uuid, and its name.
    Disconnect(String, String),
    Forget(String, String),
}

fn say(tx: &Tx, text: String) {
    let _ = tx.send(Msg::Notify(Note::local("wifi", "Wi-Fi", &text, NoteImage::None)));
}

fn nmcli(args: &[&str]) -> Option<String> {
    let out = Command::new("nmcli").args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn signal_glyph(signal: u32) -> &'static str {
    match signal {
        75.. => "signal_wifi_4_bar",
        50.. => "network_wifi_3_bar",
        25.. => "network_wifi_2_bar",
        _ => "network_wifi_1_bar",
    }
}

/// One line of `nmcli -t`: fields split on `:`, with `\:` and `\\` meaning themselves.
fn fields(line: &str) -> Vec<String> {
    let (mut out, mut field, mut chars) = (Vec::new(), String::new(), line.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => field.extend(chars.next()),
            ':' => out.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    out.push(field);
    out
}

/// A saved Wi-Fi connection.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    name: String,
    uuid: String,
    active: bool,
}

/// Rows of `nmcli -t -f NAME,UUID,TYPE,ACTIVE connection show`, Wi-Fi only.
fn parse_saved(src: &str) -> Vec<Saved> {
    src.lines().filter_map(|line| match fields(line).as_slice() {
        [name, uuid, kind, active] if kind == "802-11-wireless" => {
            Some(Saved { name: name.clone(), uuid: uuid.clone(), active: active == "yes" })
        }
        _ => None,
    }).collect()
}

fn saved() -> Vec<Saved> {
    parse_saved(&nmcli(&["-t", "-f", "NAME,UUID,TYPE,ACTIVE", "connection", "show"]).unwrap_or_default())
}

/// 802.1X is the enterprise part: nmcli says `WPA2 802.1X`, `WPA3 802.1X` and so on.
fn enterprise(security: &str) -> bool {
    security.contains("802.1X")
}

fn ask(label: String, password: bool, step: Step) -> Act {
    Act::Ask { label, password, then: Then::Wifi(step) }
}

fn ask_secret(net: Network) -> Act {
    ask(format!("Password for {} on {}", net.identity, net.ssid), true, Step::Secret(net))
}

/// How an enterprise network signs in, PEAP first since most use it.
fn methods(ssid: &str, hidden: bool) -> Vec<Item> {
    [(Eap::Peap, "PEAP"), (Eap::Ttls, "TTLS")].into_iter().map(|(eap, name)| {
        let net = Network { ssid: ssid.to_owned(), hidden, security: Security::Enterprise(eap), identity: String::new() };
        Item::new(format!("{name} with MSCHAPv2"), Icon::Glyph("person".into()), ask(format!("Username for {ssid}"), false, Step::Identity(net)))
            .sub("Enterprise · no CA certificate checked")
    }).collect()
}

/// A hidden network's choices, once it has a name.
fn securities(ssid: &str) -> Vec<Item> {
    let net = |security| Network { ssid: ssid.to_owned(), hidden: true, security, identity: String::new() };
    let mut items = vec![
        Item::new("Password", Icon::Glyph("lock".into()), ask(format!("Password for {ssid}"), true, Step::Secret(net(Security::Password))))
            .sub("WPA or WPA2 Personal"),
        Item::new("No password", Icon::Glyph("wifi".into()), Act::Task(Task::Wifi(Pick::Add(net(Security::Open))))).sub("Open"),
    ];
    items.extend(methods(ssid, true));
    items
}

/// Rows of `nmcli -t -f IN-USE,SIGNAL,SECURITY,SSID`. One SSID can be several access
/// points, and the connected one has to win the dedupe, so it's taken first.
fn parse(src: &str, saved: &[Saved]) -> Vec<Item> {
    let mut rows: Vec<(bool, u32, String, String)> = src.lines().filter_map(|line| {
        let mut f = fields(line).into_iter();
        let (inuse, signal, security, ssid) = (f.next()?, f.next()?, f.next()?, f.next()?);
        Some((inuse == "*", signal.parse().ok()?, security, ssid)).filter(|r| !r.3.is_empty())
    }).collect();
    rows.sort_by_key(|r| !r.0);
    let mut seen = HashSet::new();
    rows.into_iter().filter(|r| seen.insert(r.3.clone())).map(|(inuse, signal, security, ssid)| {
        let known = saved.iter().find(|s| s.name == ssid);
        let secured = !security.is_empty() && security != "--";
        let (act, sub) = if inuse {
            // Enter on the network you're on mustn't drop it: what it can do is a page away.
            let conn = known.or_else(|| saved.iter().find(|s| s.active));
            (Act::Open(conn.map(manage).unwrap_or_default()), "Connected")
        } else if known.is_some() {
            (Act::Task(Task::Wifi(Pick::Join(ssid.clone()))), "Saved")
        } else if enterprise(&security) {
            (Act::Open(methods(&ssid, false)), "Enterprise")
        } else if secured {
            (ask(format!("Password for {ssid}"), true, Step::Password(ssid.clone())), "Secured")
        } else {
            (Act::Task(Task::Wifi(Pick::Join(ssid.clone()))), "Open")
        };
        let tail = if matches!(act, Act::Open(_)) { Tail::More } else { Tail::None };
        Item::new(ssid, Icon::Glyph(signal_glyph(signal).into()), act).sub(sub).tail(tail)
    }).collect()
}

fn forget(s: &Saved) -> Act {
    Act::Confirm("Enter again to forget it".into(), Box::new(Act::Task(Task::Wifi(Pick::Forget(s.uuid.clone(), s.name.clone())))))
}

/// What can be done with the network you're on.
fn manage(s: &Saved) -> Vec<Item> {
    vec![
        Item::new("Disconnect", Icon::Glyph("wifi_off".into()), Act::Task(Task::Wifi(Pick::Disconnect(s.uuid.clone(), s.name.clone())))),
        Item::new("Forget", Icon::Glyph("close".into()), forget(s)).sub("Deletes its password and settings"),
    ]
}

pub fn list(_: &Ctx) -> Vec<Item> {
    if nmcli(&["-g", "WIFI", "radio"]).is_some_and(|s| s.trim() != "enabled") {
        return vec![Item::new("Turn Wi-Fi on", Icon::Glyph("signal_wifi_4_bar".into()), Act::Task(Task::Wifi(Pick::Radio(true))))];
    }
    let saved = saved();
    let rows = nmcli(&["-t", "-f", "IN-USE,SIGNAL,SECURITY,SSID", "device", "wifi", "list", "--rescan", "auto"]);
    let mut items = parse(&rows.unwrap_or_default(), &saved);
    items.push(Item::new("Hidden network", Icon::Glyph("wifi".into()), ask("Name of the hidden network".into(), false, Step::Name))
        .sub("Join one that doesn't show its name"));
    if !saved.is_empty() {
        let forgettable = saved.iter().map(|s| {
            let sub = if s.active { "Connected · Enter twice to forget" } else { "Enter twice to forget" };
            Item::new(&s.name, Icon::Glyph("wifi".into()), forget(s)).sub(sub)
        }).collect();
        items.push(Item::new("Saved networks", Icon::Glyph("keep".into()), Act::Open(forgettable))
            .sub(format!("{} remembered", saved.len())).tail(Tail::More));
    }
    items.push(Item::new("Turn Wi-Fi off", Icon::Glyph("wifi_off".into()), Act::Task(Task::Wifi(Pick::Radio(false)))));
    items
}

pub fn connect(pick: Pick, tx: &Tx) {
    match pick {
        Pick::Radio(on) => drop(nmcli(&["radio", "wifi", if on { "on" } else { "off" }])),
        Pick::Join(ssid) => {
            let known = saved().into_iter().find(|s| s.name == ssid);
            let ok = match known {
                Some(s) => nmcli(&["connection", "up", "uuid", &s.uuid]),
                None => nmcli(&["device", "wifi", "connect", &ssid]),
            };
            say(tx, format!("{} {ssid}", if ok.is_some() { "Connected to" } else { "Couldn't connect to" }));
        }
        Pick::Add(net) => add(&net, None, tx),
        Pick::Disconnect(uuid, name) => {
            let ok = nmcli(&["connection", "down", "uuid", &uuid]);
            say(tx, format!("{} {name}", if ok.is_some() { "Disconnected from" } else { "Couldn't disconnect from" }));
        }
        Pick::Forget(uuid, name) => {
            let ok = nmcli(&["connection", "delete", "uuid", &uuid]);
            say(tx, if ok.is_some() { format!("Forgot {name}") } else { format!("Couldn't forget {name}") });
        }
    }
}

/// The end of a text field: connect with what was typed.
pub fn finish(step: Step, text: &str, tx: &Tx) {
    match step {
        Step::Password(ssid) => connect_with_password(&ssid, text, tx),
        Step::Secret(net) => add(&net, Some(text), tx),
        // Left empty: nothing to join.
        Step::Name | Step::Identity(_) => {}
    }
}

/// `--ask` reads the password from stdin, which keeps it out of `ps`.
fn connect_with_password(ssid: &str, password: &str, tx: &Tx) {
    let child = Command::new("nmcli").args(["--ask", "device", "wifi", "connect", ssid])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = child else { return };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{password}");
    }
    if child.wait().is_ok_and(|s| s.success()) {
        return say(tx, format!("Connected to {ssid}"));
    }
    // A failed try leaves a saved profile with the wrong password behind.
    nmcli(&["connection", "delete", "id", ssid]);
    say(tx, format!("Couldn't connect to {ssid}"));
}

/// `nmcli connection add` for a network. Never the password: that goes in a file.
/// Its flags at 0 have NetworkManager keep it once it works, so the network is saved.
fn add_args(net: &Network) -> Vec<String> {
    let mut a = vec!["connection", "add", "type", "wifi", "con-name", &net.ssid, "ssid", &net.ssid];
    if net.hidden {
        a.extend(["802-11-wireless.hidden", "yes"]);
    }
    match net.security {
        Security::Open => {}
        Security::Password => a.extend(["wifi-sec.key-mgmt", "wpa-psk", "wifi-sec.psk-flags", "0"]),
        Security::Enterprise(eap) => a.extend([
            "wifi-sec.key-mgmt", "wpa-eap", "802-1x.eap", eap.nm(), "802-1x.phase2-auth", "mschapv2",
            "802-1x.identity", &net.identity, "802-1x.password-flags", "0",
        ]),
    }
    a.into_iter().map(str::to_owned).collect()
}

/// The line `nmcli connection up passwd-file` reads the password from.
fn secret_line(security: Security, password: &str) -> Option<String> {
    match security {
        Security::Open => None,
        Security::Password => Some(format!("802-11-wireless-security.psk:{password}\n")),
        Security::Enterprise(_) => Some(format!("802-1x.password:{password}\n")),
    }
}

/// `Connection 'x' (uuid) successfully added.`
fn added_uuid(out: &str) -> Option<String> {
    let (_, rest) = out.rsplit_once('(')?;
    let uuid = rest.split_once(')')?.0;
    (uuid.len() == 36 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| uuid.to_owned())
}

/// A password file only we can read, gone again when this is dropped.
struct Secret(PathBuf);

impl Secret {
    fn new(line: &str) -> Option<Secret> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        sweep(&dir);
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = dir.join(format!("island-wifi-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_file(&path);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).ok()?;
        let secret = Secret(path);
        f.write_all(line.as_bytes()).ok()?;
        Some(secret)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Password files of an island that ended mid-connect, so never dropped them: a kill or a
/// quit doesn't wait for a worker. Whichever process named it is gone.
fn sweep(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("island-wifi-")).and_then(|rest| rest.split('-').next());
        if pid.is_some_and(|pid| !Path::new("/proc").join(pid).exists()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Make a profile for the network, then bring it up with the password from a file.
fn add(net: &Network, password: Option<&str>, tx: &Tx) {
    let args = add_args(net);
    let added = nmcli(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let Some(uuid) = added.as_deref().and_then(added_uuid) else {
        return say(tx, format!("Couldn't connect to {}", net.ssid));
    };
    let secret = password.and_then(|p| secret_line(net.security, p));
    let file = match &secret {
        Some(line) => match Secret::new(line) {
            Some(f) => Some(f),
            None => {
                nmcli(&["connection", "delete", "uuid", &uuid]);
                return say(tx, format!("Couldn't connect to {}", net.ssid));
            }
        },
        None => None,
    };
    let mut up = vec!["connection", "up", "uuid", &uuid];
    let path = file.as_ref().map(|f| f.0.to_string_lossy().into_owned());
    if let Some(p) = &path {
        up.extend(["passwd-file", p]);
    }
    let ok = nmcli(&up).is_some();
    drop(file);
    if ok {
        return say(tx, format!("Connected to {}", net.ssid));
    }
    // Like a wrong Wi-Fi password: don't leave a profile behind that can't work.
    nmcli(&["connection", "delete", "uuid", &uuid]);
    say(tx, format!("Couldn't connect to {}", net.ssid));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(name: &str, active: bool) -> Saved {
        Saved { name: name.into(), uuid: format!("uuid-{name}"), active }
    }

    #[test]
    fn connected_access_point_wins_the_dedupe_and_colons_survive() {
        let src = " :95:WPA2:Home\n*:80:WPA2:Home\n :40:--:Cafe\\:Free\n :30:WPA2:Home\n :10:WPA3:Far\n :5:WPA2:\n";
        let items = parse(src, &[saved("Home", true)]);
        let names: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(names, ["Home", "Cafe:Free", "Far"]);
        assert_eq!(items[0].sub, "Connected");
        assert_eq!(items[1].act, Act::Task(Task::Wifi(Pick::Join("Cafe:Free".into()))));
        assert!(matches!(&items[2].act, Act::Ask { password: true, .. }), "unsaved and secured asks first");
    }

    #[test]
    fn the_network_youre_on_opens_disconnect_and_forget_and_saved_ones_say_so() {
        let items = parse("*:80:WPA2:Home\n :60:WPA2:Office\n", &[saved("Home", true), saved("Office", false)]);
        let Act::Open(inner) = &items[0].act else { panic!("Enter on the connected network must not act at once") };
        assert_eq!(inner[0].act, Act::Task(Task::Wifi(Pick::Disconnect("uuid-Home".into(), "Home".into()))));
        assert!(matches!(&inner[1].act, Act::Confirm(_, then) if **then == Act::Task(Task::Wifi(Pick::Forget("uuid-Home".into(), "Home".into())))));
        assert_eq!((items[1].sub.as_str(), &items[1].act), ("Saved", &Act::Task(Task::Wifi(Pick::Join("Office".into())))));
    }

    #[test]
    fn enterprise_networks_pick_a_method_then_ask_username_then_password() {
        let items = parse(" :70:WPA2 802.1X:eduroam\n :50:WPA1 WPA2:Plain\n", &[]);
        assert_eq!(items[0].sub, "Enterprise");
        assert!(enterprise("WPA3 802.1X") && !enterprise("WPA2 WPA3"));
        let Act::Open(methods) = &items[0].act else { panic!("a method list") };
        assert!(methods[0].title.starts_with("PEAP"), "PEAP is the default");
        let Act::Ask { password: false, then: Then::Wifi(step), .. } = &methods[0].act else { panic!("username first") };
        let Some(Act::Ask { password: true, then: Then::Wifi(Step::Secret(net)), .. }) = step.next("alice@uni.edu") else {
            panic!("then the password")
        };
        assert_eq!((net.identity.as_str(), net.security), ("alice@uni.edu", Security::Enterprise(Eap::Peap)));
        assert_eq!(step.next(""), None, "an empty username goes nowhere");
        assert!(matches!(&items[1].act, Act::Ask { then: Then::Wifi(Step::Password(_)), .. }));
    }

    #[test]
    fn nmcli_gets_the_8021x_settings_but_never_the_password() {
        let net = Network { ssid: "eduroam".into(), hidden: false, security: Security::Enterprise(Eap::Ttls), identity: "bob".into() };
        let args = add_args(&net).join(" ");
        assert_eq!(args, "connection add type wifi con-name eduroam ssid eduroam wifi-sec.key-mgmt wpa-eap 802-1x.eap ttls \
                          802-1x.phase2-auth mschapv2 802-1x.identity bob 802-1x.password-flags 0");
        assert_eq!(secret_line(net.security, "pw:x").as_deref(), Some("802-1x.password:pw:x\n"));
        let hidden = Network { ssid: "Lab".into(), hidden: true, security: Security::Password, identity: String::new() };
        assert!(add_args(&hidden).join(" ").ends_with("ssid Lab 802-11-wireless.hidden yes wifi-sec.key-mgmt wpa-psk wifi-sec.psk-flags 0"));
        assert_eq!(secret_line(Security::Password, "p").as_deref(), Some("802-11-wireless-security.psk:p\n"));
        assert_eq!(secret_line(Security::Open, "p"), None);
    }

    #[test]
    fn a_hidden_network_asks_its_name_then_how_its_secured() {
        let Some(Act::Open(choices)) = Step::Name.next("Lab (2)") else { panic!("security choices") };
        assert_eq!(choices.len(), 4);
        assert!(matches!(&choices[1].act, Act::Task(Task::Wifi(Pick::Add(n))) if n.hidden && n.security == Security::Open));
        assert_eq!(Step::Name.next(""), None);
    }

    #[test]
    fn password_files_go_when_dropped_or_when_their_island_is_gone() {
        let dir = std::env::temp_dir().join(format!("island-sweep-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (dead, ours, other) = (dir.join("island-wifi-999999999-0"), dir.join(format!("island-wifi-{}-7", std::process::id())), dir.join("notes"));
        for f in [&dead, &ours, &other] {
            fs::write(f, "x").unwrap();
        }
        sweep(&dir);
        assert!(!dead.exists() && ours.exists() && other.exists());
        let s = Secret(ours.clone());
        drop(s);
        assert!(!ours.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_connections_and_new_uuids_read_from_nmcli() {
        let src = "Home:1111:802-11-wireless:yes\nWired connection 1:2222:802-3-ethernet:yes\nCafe\\:Free:3333:802-11-wireless:no\n";
        assert_eq!(parse_saved(src), [Saved { name: "Home".into(), uuid: "1111".into(), active: true },
                                      Saved { name: "Cafe:Free".into(), uuid: "3333".into(), active: false }]);
        let out = "Connection 'a (b)' (5f3c2a1e-0d4b-4c3a-9e2f-1a2b3c4d5e6f) successfully added.\n";
        assert_eq!(added_uuid(out).as_deref(), Some("5f3c2a1e-0d4b-4c3a-9e2f-1a2b3c4d5e6f"));
        assert_eq!(added_uuid("Error: nope"), None);
    }
}
