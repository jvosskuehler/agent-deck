use deck_core::chats::letter::Letter;
use deck_core::chats::post::{Outcome, Post};
use deck_core::chats::{Chat, DIR, Place};

use super::*;

#[test]
fn letters_cross_the_link_both_ways_and_go_out_again_after_a_cut() {
    let w = World::new();
    let post = Post::new(w.dir.path().join("app").join(DIR));
    let letter = |id: &str, place| Letter { id: id.into(), to: Chat { id: "weg".into(), ..Default::default() }, from: None, place, bypass: None, text: "hallo".into(), at: unix_now() };
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    assert_eq!(far.hear_mail(), Mail::Chats { all: vec![] });

    let there = Chat { id: "s9".into(), title: "dort".into(), ..Default::default() };
    far.say(ToDeck::Mail { mail: Mail::Chats { all: vec![there.clone()] } });
    wait("Liste von dort", || post.there() == [there.clone()] && post.is_up());

    far.say(ToDeck::Mail { mail: Mail::Letter { letter: Box::new(letter("server-1", Place::Server)) } });
    let Mail::Done { outcome } = far.hear_mail() else { panic!("keine Antwort") };
    assert!(outcome.id == "server-1" && outcome.problem.starts_with("CHAT_GONE"), "{outcome:?}");

    post.put(&letter("laptop-1", Place::Laptop)).unwrap();
    assert!(matches!(far.hear_mail(), Mail::Letter { letter } if letter.id == "laptop-1"));
    // Ohne Bestätigung abgebrochen: die nächste Verbindung schickt ihn noch einmal.
    drop(far.say.send(vec![]));
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    let again = std::iter::repeat_with(|| far.hear_mail()).find(|m| matches!(m, Mail::Letter { .. }));
    assert!(matches!(again, Some(Mail::Letter { letter }) if letter.id == "laptop-1"));
    far.say(ToDeck::Mail { mail: Mail::Done { outcome: Outcome { id: "laptop-1".into(), problem: String::new() } } });
    wait("bestätigt", || post.waiting().is_empty());
    assert_eq!(post.outcome("laptop-1").map(|o| o.problem), Some(String::new()));
}

#[test]
fn an_order_from_the_server_needs_a_repos_folder_and_never_leaves_it() {
    use deck_core::chats::task::{Do, Task};
    let w = World::new();
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    let order = |id: &str, cwd: &str| {
        let what = Do::Start { cwd: cwd.into(), prompt: "x".into(), model: None, effort: None };
        far.say(ToDeck::Mail { mail: Mail::Task { task: Box::new(Task { id: id.into(), name: "bau".into(), what, from: None, shell: None, bypass: Some(true), at: unix_now() }) } });
        std::iter::repeat_with(|| far.hear_mail()).find_map(|m| if let Mail::Report { report } = m { Some(report) } else { None }).unwrap()
    };
    let r = order("t-1", ".");
    assert!(r.id == "t-1" && r.code == 1 && r.text.starts_with("WORKERS_NO_FOLDER"), "{r:?}");

    let repos = w.dir.path().join("repos");
    std::fs::create_dir_all(&repos).unwrap();
    w.hub.set_guests(Some(repos));
    assert!(order("t-2", "..").text.starts_with("WORKER_FOLDER_REFUSED"));
    // Hier liegt kein deck-worker.exe.
    assert!(order("t-3", ".").text.starts_with("WORKER_NOT_STARTED"));
}
