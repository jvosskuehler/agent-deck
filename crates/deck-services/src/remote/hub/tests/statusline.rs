//! Was die Statuszeilen auf dem Server vom Deck erfahren.

use super::*;

#[test]
fn the_server_learns_the_deck_titles_of_its_chats_and_each_change_once() {
    let w = World::new(true);
    let name = w.hub.open("A1", Some("s1"), None);
    let title = |t: &str| save_json(&w.state("summaries/s1.json"), &serde_json::json!({"title": t})).unwrap();
    title("Mails: Spam");
    let far = w.far();
    let _ = far.start();
    far.say(ToDeck::Hello { v: 1, now: 0.0 });
    let told = |t: &str| ToServer::Titles { titles: BTreeMap::from([(name.clone(), SessionTitle { session_id: "s1".into(), title: t.into() })]) };
    assert_eq!(far.hear(), told("Mails: Spam"));
    far.say(ToDeck::Ping);
    std::thread::sleep(Duration::from_millis(50));
    title("Mails: DMARC");
    far.say(ToDeck::Ping);
    assert_eq!(far.hear(), told("Mails: DMARC"), "unverändert blieb es still");
}

#[test]
fn the_server_learns_what_the_tiles_of_its_chats_show_and_each_change_once() {
    let w = World::new(true);
    let name = w.hub.open("A1", Some("s1"), None);
    let far = w.far();
    let _ = far.start();
    far.say(ToDeck::Hello { v: 1, now: 0.0 });
    let tiles = || std::iter::repeat_with(|| far.hear_any()).find_map(|m| if let ToServer::Tiles { tiles } = m { Some(tiles) } else { None }).unwrap();
    assert_eq!(tiles()[&name]["slot"], "A1", "auch ohne Ticket steht der Name der Kachel fest");
    far.say(ToDeck::Ping);
    std::thread::sleep(Duration::from_millis(50));
    save_json(&w.state("A1.refs.json"), &serde_json::json!({"ticket": "DEMO-4116", "ticket_source": "branch"})).unwrap();
    far.say(ToDeck::Ping);
    assert_eq!(tiles()[&name]["ticket"], "DEMO-4116", "unverändert blieb es still");
}
