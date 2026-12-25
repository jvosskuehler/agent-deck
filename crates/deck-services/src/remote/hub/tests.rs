use std::io::Write;
use std::sync::mpsc::channel;

use deck_core::remote::proto::{ToDeck, decode, encode};

use super::*;
use crate::remote::bundle::PROGRAMS;
use crate::remote::ssh::{Link, Output};
use deck_core::remote::host::Host;
use deck_core::claude::session_copy::Owner;
use deck_core::remote::proto::Live;
use std::io::Read;
use std::sync::mpsc::Receiver;

/// Ein gespielter Server: jede Verbindung ist ein Paar Kanäle.
#[derive(Default)]
struct FakeSsh {
    installed: Mutex<bool>,
    dead: Mutex<bool>,
    uploads: Mutex<usize>,
    links: Mutex<Vec<Far>>,
}

struct Far {
    say: Sender<Vec<u8>>,
    heard: Receiver<Vec<u8>>,
}

struct Pipe(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv().unwrap_or_default();
        }
        let n = self.1.len().min(buf.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Hears(Sender<Vec<u8>>);

impl Write for Hears {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.send(b.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Ssh for FakeSsh {
    fn run(&self, _: &Host, _: &str, _: &[u8], _: Duration) -> Result<Output, String> {
        *self.uploads.lock().unwrap() += 1;
        *self.installed.lock().unwrap() = true;
        Ok(Output::default())
    }

    fn open(&self, _: &Host, _: &str) -> Result<Link, String> {
        let (say, out) = channel();
        let (input, heard) = channel();
        let (installed, dead) = (*self.installed.lock().unwrap(), *self.dead.lock().unwrap());
        let ends = say.clone();
        if installed && !dead {
            self.links.lock().unwrap().push(Far { say, heard });
        }
        let code = if dead { 255 } else if installed { 1 } else { 127 };
        let ends = if installed && !dead { Some(ends) } else { None };
        Ok(Link {
            input: Box::new(Hears(input)),
            output: Box::new(Pipe(out, vec![])),
            finish: Box::new(move || (code, String::new())),
            abort: Box::new(move || {
                if let Some(e) = &ends {
                    let _ = e.send(vec![]);
                }
            }),
        })
    }
}

struct World {
    ssh: Arc<FakeSsh>,
    hub: Hub,
    dir: tempfile::TempDir,
    remote: Remote,
}

fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < until, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl World {
    fn new(mode: bool) -> World {
        let dir = tempfile::tempdir().unwrap();
        let p = HubPaths { state_dir: dir.path().join("state"), linux_dir: dir.path().join("linux"), claude_dir: dir.path().join("claude") };
        std::fs::create_dir_all(&p.linux_dir).unwrap();
        std::fs::create_dir_all(&p.state_dir).unwrap();
        for f in PROGRAMS {
            std::fs::write(p.linux_dir.join(f), f).unwrap();
        }
        let ssh = Arc::new(FakeSsh::default());
        let hub = Hub::new(ssh.clone(), p, Arc::new(|_| {}));
        let mirror = dir.path().join("mirror").to_string_lossy().into_owned();
        let remote = Remote { host: Host::parse("box").unwrap(), home: "/home/dev".into(), repos_root: "/home/dev/repos".into(), mirror, remote_control: false };
        hub.configure(Some(remote.clone()), "d1", mode);
        hub.start();
        World { ssh, hub, dir, remote }
    }

    fn far(&self) -> Far {
        wait("Verbindung", || !self.ssh.links.lock().unwrap().is_empty());
        self.ssh.links.lock().unwrap().remove(0)
    }

    fn state(&self, f: &str) -> PathBuf {
        self.dir.path().join("state").join(f)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.hub.stop();
    }
}

impl Far {
    fn say(&self, m: ToDeck) {
        let _ = self.say.send(encode(&m).into_bytes());
    }
    fn hear(&self) -> ToServer {
        decode(&String::from_utf8(self.heard.recv_timeout(Duration::from_secs(10)).unwrap()).unwrap()).unwrap()
    }
}

fn file(name: &str) -> ToDeck {
    ToDeck::File { name: name.into(), file: "json".into(), stamp: "s".into(), text: r#"{"slot":"A1","status":"done","ts":1}"#.into() }
}

#[test]
fn missing_programs_are_copied_once_and_the_state_reaches_the_slot() {
    let w = World::new(true);
    let far = w.far();
    assert_eq!(*w.ssh.uploads.lock().unwrap(), 1);
    assert!(matches!(far.hear(), ToServer::Start { deck, .. } if deck == "d1"));
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    wait("verbunden", || w.hub.status().link == LinkState::Up);
    let name = w.hub.open("A1", None, None);
    assert_eq!(far.hear(), ToServer::Resend { name: name.clone() });
    far.say(file(&name));
    wait("Zustand", || w.state("A1.json").exists());
    far.say(ToDeck::Live { sessions: vec![Live { name: name.clone(), session_id: "sid".into(), account: Some("main".into()) }] });
    wait("Session bekannt", || w.hub.slots().sessions[&name].session_id == "sid");
    assert_eq!(w.hub.open("B2", Some("sid"), None), name, "dieselbe Sitzung im anderen Slot");
}

#[test]
fn closing_offline_ends_the_session_as_soon_as_the_server_is_back() {
    let w = World::new(true);
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    let name = w.hub.open("A1", None, None);
    *w.ssh.dead.lock().unwrap() = true;
    drop(far.say.send(vec![]));
    wait("getrennt", || matches!(w.hub.status().link, LinkState::Down(_)));
    assert!(w.hub.close("A1") && !w.hub.close("A1"));
    *w.ssh.dead.lock().unwrap() = false;
    w.hub.retry_now();
    let far = w.far();
    assert!(matches!(far.hear(), ToServer::Start { .. }));
    assert_eq!(far.hear(), ToServer::Kill { name: name.clone() });
    far.say(file(&name));
    far.say(ToDeck::Killed { name });
    wait("erledigt", || w.hub.slots() == RemoteSlots::default());
    assert!(!w.state("A1.json").exists(), "der geschlossene Slot bleibt leer");
}

#[test]
fn with_the_mode_off_the_link_lives_only_as_long_as_sessions_do() {
    let w = World::new(false);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((w.hub.status().link, w.ssh.links.lock().unwrap().len()), (LinkState::Off, 0));
    w.hub.open("A1", None, None);
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    wait("verbunden", || w.hub.status().link == LinkState::Up);
    assert!(w.state(FILE).exists());
    // Ein anderer Server: die alten Namen gelten dort nicht.
    let other = Remote { host: Host::parse("other").unwrap(), ..w.remote.clone() };
    w.hub.configure(Some(other), "d1", false);
    wait("aus", || w.hub.status().link == LinkState::Off);
    assert!(w.hub.slots().sessions.is_empty());
}

#[test]
fn a_gap_in_a_transcript_reconnects_with_the_real_length() {
    let w = World::new(true);
    let far = w.far();
    let _ = far.hear();
    let path = "/home/dev/.claude/projects/p/a.jsonl".to_string();
    far.say(ToDeck::Log { path: path.clone(), off: 0, text: "eins\n".into() });
    far.say(ToDeck::Log { path: path.clone(), off: 99, text: "x\n".into() });
    w.hub.retry_now();
    let far = w.far();
    assert!(matches!(far.hear(), ToServer::Start { logs, .. } if logs.get(&path) == Some(&5)));
}

#[test]
fn git_never_runs_on_another_server_than_the_one_it_was_meant_for() {
    let w = World::new(false);
    let before = *w.ssh.uploads.lock().unwrap();
    assert!(w.hub.git("anderer", "/home/dev/x", &["status"], Duration::from_secs(1)).is_err());
    assert_eq!(*w.ssh.uploads.lock().unwrap(), before, "kein Aufruf");
    assert_eq!(w.hub.git("box", "/home/dev/x", &["status"], Duration::from_secs(1)), Ok((0, String::new())));
    w.hub.configure(None, "d1", false);
    assert!(w.hub.git("box", "/home/dev/x", &["status"], Duration::from_secs(1)).is_err(), "Server entfernt");
}

#[test]
fn the_accounts_go_out_with_every_connection_and_their_state_comes_back() {
    let w = World::new(true);
    let list = vec![ServerAccount { id: "main".into(), ..Default::default() }, ServerAccount { id: "zwei".into(), ..Default::default() }];
    let far = w.far();
    let _ = far.hear();
    far.say(ToDeck::Hello { v: 1, now: unix_now() - 100.0 });
    w.hub.set_accounts(list.clone());
    w.hub.set_accounts(list.clone());
    assert_eq!(far.hear(), ToServer::Accounts { accounts: list.clone() });
    assert_eq!(w.hub.status().login("zwei"), None);
    let state = |id: &str, state| AccountLogin { id: id.into(), state, until: None };
    far.say(ToDeck::Logins { accounts: vec![state("main", LoginState::SignedIn), state("zwei", LoginState::Expired)] });
    wait("Stand", || w.hub.status().login("zwei") == Some(LoginState::Expired));

    let name = w.hub.open("A1", None, None);
    assert_eq!(far.hear(), ToServer::Resend { name: name.clone() }, "die Liste ging nur einmal hinaus");
    assert_eq!(w.hub.runs_as("A1"), None);
    far.say(ToDeck::Live { sessions: vec![Live { name, session_id: "sid".into(), account: Some("zwei".into()) }] });
    wait("Konto", || w.hub.runs_as("A1") == Some(Some("zwei".into())));

    // Der Verbrauch zählt nach der Uhr des Laptops und nur für seine Konten.
    let there = unix_now() - 100.0;
    let text = format!("{{\"ts\":{there},\"session\":{{\"percent\":12}}}}");
    far.say(ToDeck::Usage { account: "fremd".into(), text: text.clone() });
    far.say(ToDeck::Usage { account: "zwei".into(), text });
    let state_dir = w.state("");
    wait("Verbrauch", || deck_core::claude::usage_live::read(&state_dir, "zwei").is_some_and(|l| (l.ts - unix_now()).abs() < 30.0));
    assert!(deck_core::claude::usage_live::read(&state_dir, "fremd").is_none());

    *w.ssh.dead.lock().unwrap() = true;
    drop(far.say.send(vec![]));
    wait("getrennt", || matches!(w.hub.status().link, LinkState::Down(_)));
    assert_eq!(w.hub.status().login("zwei"), Some(LoginState::Expired), "der letzte Stand bleibt");
    *w.ssh.dead.lock().unwrap() = false;
    w.hub.retry_now();
    let far = w.far();
    let _ = far.hear();
    assert_eq!(far.hear(), ToServer::Accounts { accounts: list });
}

#[test]
fn the_settings_learn_the_sign_ins_before_the_first_agent_runs_there() {
    let w = World::new(false);
    std::thread::sleep(Duration::from_millis(50));
    assert!(w.ssh.links.lock().unwrap().is_empty(), "ohne Bedarf keine Verbindung");
    w.hub.peek();
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: 0.0 });
    wait("verbunden", || w.hub.status().link == LinkState::Up);
}

#[test]
fn a_restart_keeps_its_number_until_it_is_called_off() {
    let w = World::new(false);
    let name = w.hub.open("A1", None, None);
    assert_eq!(w.hub.renewal(&name), 0);
    w.hub.renew("A1");
    let first = w.hub.renewal(&name);
    assert!(first > 0);
    // Ein neuer Name trüge jetzt eine andere Zeit.
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!((w.hub.open("A1", None, None), w.hub.renewal(&name)), (name.clone(), first));
    assert_eq!(w.hub.open("A1", Some("dem Hub noch neu"), None), name, "sonst liefe die alte Sitzung ohne Fenster weiter");
    w.hub.cancel_renew("A1");
    assert_eq!(w.hub.renewal(&name), 0);
    assert_ne!(w.hub.open("A1", None, None), name);
}

#[test]
fn somebody_else_under_the_same_id_counts_as_unchecked_until_the_server_says_so() {
    let w = World::new(true);
    let owned = |who: &str| ServerAccount { id: "main".into(), owner: Some(Owner { account: who.into(), org: "o".into() }), ..Default::default() };
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: 0.0 });
    w.hub.set_accounts(vec![owned("a")]);
    far.say(ToDeck::Logins { accounts: vec![AccountLogin { id: "main".into(), state: LoginState::SignedIn, until: None }] });
    wait("Stand", || w.hub.status().login("main").is_some());
    w.hub.set_accounts(vec![ServerAccount { label: "neu".into(), ..owned("a") }]);
    assert!(w.hub.status().login("main").is_some(), "ein neuer Name ändert nichts");
    w.hub.set_accounts(vec![owned("b")]);
    assert_eq!(w.hub.status().login("main"), None);
}
