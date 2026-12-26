//! Der Abgleich (`remote::sync`) gegen einen gespielten Server: welche Datei wohin geht und
//! dass keine Seite etwas verliert. Zusammengeführt wird mit echtem git.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use deck_core::remote::Remote;
use deck_core::remote::sync::{Done, Look, Put, Seen, hash};
use deck_services::remote::sync::files::Layout;
use deck_services::remote::sync::store::Store;
use deck_services::remote::sync::{Far, Report, TOO_MANY, projects, run};

#[derive(Default)]
struct Server {
    files: RefCell<BTreeMap<String, String>>,
    puts: RefCell<Vec<Put>>,
    /// Ändert sich zwischen Blick und Schreiben.
    sudden: RefCell<Option<(String, String)>>,
}

const MEM: &str = "/home/j/.claude/projects/-home-j-Repos/memory";

impl Far for Server {
    fn look(&self, ask: &Look) -> Result<Seen, String> {
        let f = self.files.borrow();
        let asked = |p: &String| ask.paths.contains(p) || ask.memories && p.contains("/memory/");
        let files = f.iter().filter(|(p, _)| asked(p)).map(|(p, t)| (p.clone(), hash(t.as_bytes()))).collect();
        let texts = f.iter().filter(|(p, _)| ask.read.contains(p)).map(|(p, t)| (p.clone(), t.clone())).collect();
        Ok(Seen { files, texts })
    }

    fn put(&self, put: &Put, bytes: Vec<Vec<u8>>) -> Result<Done, String> {
        let mut f = self.files.borrow_mut();
        f.extend(self.sudden.borrow_mut().take());
        let mut done = Done::default();
        for (p, b) in put.files.iter().zip(bytes) {
            if f.get(&p.path).map(|t| hash(t.as_bytes())) != p.expect {
                done.skipped.push(p.path.clone());
            } else if p.remove {
                f.remove(&p.path);
            } else {
                f.insert(p.path.clone(), String::from_utf8(b).unwrap());
            }
        }
        self.puts.borrow_mut().push(put.clone());
        Ok(done)
    }
}

struct Laptop {
    dir: tempfile::TempDir,
    server: Server,
}

impl Laptop {
    fn new() -> Laptop {
        let l = Laptop { dir: tempfile::tempdir().unwrap(), server: Server::default() };
        l.write("home/.claude/CLAUDE.md", "Regeln\r\n");
        l
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p.replace('/', "\\"))
    }

    fn write(&self, p: &str, text: &str) {
        fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
        fs::write(self.at(p), text).unwrap();
    }

    fn layout(&self) -> Layout {
        let remote = Remote { home: "/home/j".into(), repos_root: "/home/j/Repos".into(), ..Default::default() };
        let s = |p: &str| self.at(p).to_string_lossy().into_owned();
        Layout::new(self.at("home/.claude"), s("home"), s("Repos"), remote, vec!["werkzeug".into(), "../home".into()])
    }

    /// Eine Erinnerung im Projekt des Repos-Ordners.
    fn mem(&self, name: &str) -> String {
        let project = deck_core::claude::summarize::enc_cwd(&self.at("Repos").to_string_lossy());
        format!("home/.claude/projects/{project}/memory/{name}")
    }

    fn go(&self) -> Result<Report, String> {
        run(&self.server, &self.layout(), &mut Store::open(self.at("store")), false)
    }

    fn there(&self, p: &str) -> Option<String> {
        self.server.files.borrow().get(p).cloned()
    }

    fn set_there(&self, p: &str, text: Option<&str>) {
        let mut f = self.server.files.borrow_mut();
        match text {
            Some(t) => f.insert(p.into(), t.into()),
            None => f.remove(p),
        };
    }

    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.at(p)).unwrap_or_default()
    }
}

#[test]
fn rules_skills_and_memories_arrive_and_nothing_secret() {
    let l = Laptop::new();
    for p in [
        "home/.claude/.credentials.json", "home/.claude/sonar-token.txt", "home/.claude/history.jsonl", "home/.claude/hooks/a.py", "home/.claude/hooks/a.log",
        "home/.claude/skills/s/SKILL.md", "home/.claude/skills/synced/x/SKILL.md", "home/.claude/skills/s/node_modules/x.js", "Repos/CLAUDE.md",
        "Repos/geheim.txt", "Repos/werkzeug/w.py", "home/.claude/projects/C--anders/memory/b.md",
    ] {
        l.write(p, "x\r\n");
    }
    l.write(&l.mem("MEMORY.md"), "- a\r\n");
    l.write("home/.claude/settings.json", r#"{"language":"german","apiKeyHelper":"x"}"#);
    l.go().unwrap();
    let got: Vec<String> = l.server.files.borrow().keys().cloned().collect();
    assert_eq!(got, [
        "/home/j/.claude/CLAUDE.md", "/home/j/.claude/hooks/a.py", "/home/j/.claude/projects/-home-j-Repos/memory/MEMORY.md", "/home/j/.claude/projects/C--anders/memory/b.md",
        "/home/j/.claude/rules/agent-deck-server.md", "/home/j/.claude/skills/s/SKILL.md", "/home/j/Repos/CLAUDE.md", "/home/j/Repos/werkzeug/w.py",
    ]);
    assert_eq!(l.there(&format!("{MEM}/MEMORY.md")).unwrap(), "- a\n");
    let settings = l.server.puts.borrow()[0].settings.clone().unwrap();
    assert_eq!(serde_json::Value::Object(settings), serde_json::json!({"language": "german"}));

    assert_eq!(l.go().unwrap(), Report::default());
    assert_eq!(l.server.puts.borrow().len(), 1, "ohne Änderung kein Schreiben");
    assert_eq!(l.read(&l.mem("MEMORY.md")), "- a\r\n", "hier bleibt die Datei, wie sie ist");
}

#[test]
fn memories_travel_both_ways_and_two_edits_are_joined() {
    let l = Laptop::new();
    let (m, a) = (l.mem("MEMORY.md"), l.mem("a.md"));
    l.write(&m, "- eins\n- zwei\n- drei\n");
    l.write(&a, "alt\n");
    l.go().unwrap();

    l.write(&m, "- eins hier\n- zwei\n- drei\n");
    l.set_there(&format!("{MEM}/MEMORY.md"), Some("- eins\n- zwei\n- drei\n- vier dort\n"));
    l.set_there(&format!("{MEM}/a.md"), Some("neu von dort\n"));
    l.set_there("/home/j/.claude/projects/-home-j-Repos-api/memory/b.md", Some("api\n"));
    l.go().unwrap();
    let both = "- eins hier\n- zwei\n- drei\n- vier dort\n";
    assert_eq!((l.read(&m).as_str(), l.there(&format!("{MEM}/MEMORY.md")).unwrap().as_str()), (both, both));
    assert_eq!(l.read(&a), "neu von dort\n");
    assert_eq!(l.read(&l.mem("b.md").replace("/memory", "-api/memory")), "api\n");

    // Dieselbe Zeile auf beiden Seiten: beide Fassungen bleiben.
    l.write(&a, "hier\n");
    l.set_there(&format!("{MEM}/a.md"), Some("dort\n"));
    l.go().unwrap();
    assert_eq!(l.read(&a), "hier\ndort\n");
    assert_eq!(l.go().unwrap(), Report::default());
}

#[test]
fn a_removal_follows_but_a_change_wins_and_the_old_text_is_kept() {
    let l = Laptop::new();
    for n in ["a.md", "b.md", "c.md"] {
        l.write(&l.mem(n), n);
    }
    l.go().unwrap();
    fs::remove_file(l.at(&l.mem("a.md"))).unwrap();
    l.set_there(&format!("{MEM}/b.md"), None);
    fs::remove_file(l.at(&l.mem("c.md"))).unwrap();
    l.set_there(&format!("{MEM}/c.md"), Some("geändert"));
    l.go().unwrap();
    assert_eq!(l.there(&format!("{MEM}/a.md")), None);
    assert!(!l.at(&l.mem("b.md")).exists());
    assert_eq!(l.read(&l.mem("c.md")), "geändert");
    let day = fs::read_dir(l.at("store/replaced")).unwrap().next().unwrap().unwrap().path();
    let kept: Vec<String> = fs::read_dir(day).unwrap().map(|e| fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    assert_eq!(kept, ["b.md"]);
}

#[test]
fn at_the_first_meeting_the_laptop_leads_and_nothing_is_doubled() {
    let l = Laptop::new();
    l.write(&l.mem("MEMORY.md"), "- [A](a.md) neu\n");
    l.write(&l.mem("a.md"), "neu\n");
    l.set_there(&format!("{MEM}/MEMORY.md"), Some("- [A](a.md) alt\n- [B](b.md) nur dort\n- [C](c.md) längst weg\n"));
    l.set_there(&format!("{MEM}/a.md"), Some("alt\n"));
    l.set_there(&format!("{MEM}/b.md"), Some("b\n"));
    l.go().unwrap();
    let list = "- [A](a.md) neu\n- [B](b.md) nur dort\n";
    assert_eq!((l.read(&l.mem("MEMORY.md")).as_str(), l.there(&format!("{MEM}/MEMORY.md")).unwrap().as_str()), (list, list));
    assert_eq!((l.read(&l.mem("a.md")).as_str(), l.there(&format!("{MEM}/a.md")).unwrap().as_str(), l.read(&l.mem("b.md")).as_str()), ("neu\n", "neu\n", "b\n"));
    assert!(l.server.puts.borrow()[0].files.iter().all(|f| f.save || !f.path.starts_with(MEM)), "die alte Fassung bleibt dort liegen");
    assert_eq!(l.go().unwrap(), Report::default());
}

#[test]
fn a_linked_folder_here_never_lets_an_old_copy_there_through() {
    let l = Laptop::new();
    l.write(&l.mem("a.md"), "a");
    let real = l.at(&l.mem("a.md")).parent().unwrap().to_path_buf();
    let api = real.parent().unwrap().to_string_lossy().into_owned() + "-api";
    fs::create_dir_all(&api).unwrap();
    let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(format!(r"{api}\memory")).arg(&real).output().unwrap();
    assert!(made.status.success());
    let there = "/home/j/.claude/projects/-home-j-Repos-api/memory/geloescht.md";
    l.set_there(there, Some("alt"));
    l.go().unwrap();
    l.go().unwrap();
    assert_eq!(fs::read_dir(&real).unwrap().count(), 1);
    assert!(l.there(there).is_some(), "dort bleibt sie liegen");
}

#[test]
fn a_vanished_folder_is_not_taken_for_cleaning_up() {
    let l = Laptop::new();
    for i in 0..30 {
        l.write(&l.mem(&format!("{i}.md")), "x");
    }
    l.go().unwrap();
    fs::remove_dir_all(l.at(&l.mem("x")).parent().unwrap()).unwrap();
    assert!(l.go().unwrap_err().starts_with(TOO_MANY));
    assert_eq!(l.server.files.borrow().keys().filter(|p| p.starts_with(MEM)).count(), 30);
    run(&l.server, &l.layout(), &mut Store::open(l.at("store")), true).unwrap();
    assert_eq!(l.server.files.borrow().keys().filter(|p| p.starts_with(MEM)).count(), 0, "auf Wunsch doch");
}

#[test]
fn rules_changed_on_the_server_give_way_and_foreign_ones_stay() {
    let l = Laptop::new();
    l.write("home/.claude/skills/s/SKILL.md", "s");
    l.set_there("/home/j/.claude/CLAUDE.md", Some("vom Server"));
    l.set_there("/home/j/.claude/skills/eigen/SKILL.md", Some("e"));
    l.go().unwrap();
    assert_eq!(l.there("/home/j/.claude/CLAUDE.md").unwrap(), "Regeln\n");
    assert!(l.server.puts.borrow()[0].files.iter().any(|f| f.path.ends_with("CLAUDE.md") && f.save));
    fs::remove_dir_all(l.at("home/.claude/skills/s")).unwrap();
    l.go().unwrap();
    assert_eq!(l.there("/home/j/.claude/skills/s/SKILL.md"), None);
    assert!(l.there("/home/j/.claude/skills/eigen/SKILL.md").is_some());
}

#[test]
fn a_change_in_the_very_moment_is_left_for_the_next_round() {
    let l = Laptop::new();
    l.write(&l.mem("a.md"), "eins\n");
    l.go().unwrap();
    l.write(&l.mem("a.md"), "eins\nhier\n");
    let path = format!("{MEM}/a.md");
    *l.server.sudden.borrow_mut() = Some((path.clone(), "dort\neins\n".into()));
    l.go().unwrap();
    assert_eq!(l.there(&path).unwrap(), "dort\neins\n");
    l.go().unwrap();
    assert_eq!((l.there(&path).unwrap(), l.read(&l.mem("a.md"))), ("dort\neins\nhier\n".into(), "dort\neins\nhier\n".into()));
}

#[test]
fn the_list_for_the_server_names_repos_and_worktrees() {
    let l = Laptop::new();
    let git = |dir: &Path, args: &[&str]| assert!(Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap().status.success());
    let api = l.at("Repos/api");
    fs::create_dir_all(&api).unwrap();
    git(&api, &["init", "-q", "-b", "main"]);
    git(&api, &["remote", "add", "origin", "https://ich:geheim@example.org/api.git"]);
    git(&api, &["commit", "-q", "--allow-empty", "-m", "x"]);
    git(&api, &["worktree", "add", "-q", "-b", "fix/a", "../wt/1-api"]);
    let root = l.at("Repos");
    let all: Vec<(String, String)> = projects::checkouts(&root).into_iter().map(|c| (c.path, c.branch)).collect();
    assert_eq!(all, [("api".into(), "main".into()), ("wt/1-api".into(), "fix/a".into())]);
    let repos: Vec<(String, String)> = projects::repos(&root).into_iter().map(|r| (r.path, r.origin)).collect();
    assert_eq!(repos, [("api".into(), "https://example.org/api.git".into())]);
}
