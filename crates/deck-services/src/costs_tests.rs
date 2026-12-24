use super::*;

/// 2026-11-16 12:00 MEZ.
const NOW: f64 = 1_794_826_800.0;

fn line(id: &str, cwd: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"2026-11-16T09:00:00Z","cwd":"{cwd}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":1}}}}}}"#
    )
}

fn quiet() -> Log {
    Arc::new(|_| {})
}

#[test]
fn subagent_files_point_to_their_session() {
    let (k, p) = file_key(Path::new(r"C:\x\proj\abc-123\subagents\agent-9.jsonl"));
    assert_eq!((k.as_str(), p.as_deref()), ("abc-123/agent-9", Some("abc-123")));
    let (k, p) = file_key(Path::new(r"C:\x\proj\abc-123.jsonl"));
    assert_eq!((k.as_str(), p), ("abc-123", None));
}

#[test]
fn a_half_written_last_line_waits_for_the_next_scan() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("s1.jsonl");
    let cwd = r"C:\\R\\wt\\4258-api";
    fs::write(&f, format!("{}\n{}", line("a", cwd), line("b", cwd))).unwrap();
    let mut s = CostScanner::new(vec![d.path().to_path_buf()]);
    s.scan(NOW, "DEMO").unwrap();
    assert_eq!(s.ledger().len(), 1);
    fs::write(&f, format!("{}\n{}\n", line("a", cwd), line("b", cwd))).unwrap();
    s.scan(NOW, "DEMO").unwrap();
    assert_eq!(s.ledger().len(), 2);
}

#[test]
fn every_account_folder_is_read_and_a_reply_in_two_of_them_counts_once() {
    let main = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    fs::create_dir_all(main.path().join("p1")).unwrap();
    fs::create_dir_all(other.path().join("p1")).unwrap();
    fs::write(main.path().join("p1").join("s1.jsonl"), format!("{}\n{}\n", line("a", "C:/x"), line("b", "C:/x"))).unwrap();
    fs::write(other.path().join("p1").join("s1.jsonl"), format!("{}\n{}\n", line("b", "C:/x"), line("c", "C:/x"))).unwrap();
    let mut s = CostScanner::new(vec![main.path().to_path_buf(), other.path().to_path_buf(), main.path().to_path_buf()]);
    let stats = s.scan(NOW, "").unwrap();
    assert_eq!(stats.roots_read, 2, "derselbe Ordner zweimal genannt wird einmal gelesen");
    assert_eq!(s.ledger().len(), 3, "a, b, c: b steht in beiden Konten");
}

#[test]
fn a_missing_account_folder_is_no_error_but_no_folder_at_all_is() {
    let main = tempfile::tempdir().unwrap();
    let mut s = CostScanner::new(vec![main.path().to_path_buf(), main.path().join("fehlt")]);
    assert!(s.scan(NOW, "").is_ok());
    let file = main.path().join("datei");
    fs::write(&file, "x").unwrap();
    let mut broken = CostScanner::new(vec![file]);
    assert!(broken.scan(NOW, "").is_err(), "eine Datei statt eines Ordners ist nicht lesbar");
}

#[test]
fn a_new_view_has_a_new_number_and_a_new_prefix_reads_everything_again() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("s1.jsonl"), format!("{}\n", line("a", r"C:\\R\\wt\\4258-api"))).unwrap();
    let svc = CostService::new(quiet(), Arc::new(|_| true), None);
    assert_eq!(svc.view_since(0), None, "vor dem ersten Lauf nichts Neues");
    svc.set_input(vec![d.path().to_path_buf()], "");
    assert!(svc.scan_now(NOW));
    let (n, v) = svc.view_since(0).unwrap();
    let ticket = |v: &CostView| v.ranges[1].series[0].ticket.clone();
    assert_eq!(ticket(v.as_ref().unwrap()), "4258");
    assert_eq!(svc.view_since(n), None);
    svc.set_input(vec![d.path().to_path_buf()], "DEMO");
    assert!(svc.scan_now(NOW));
    let (_, v) = svc.view_since(n).unwrap();
    assert_eq!(ticket(v.as_ref().unwrap()), "DEMO-4258");
}

#[test]
fn a_closed_folder_keeps_what_was_counted_and_goes_on_where_it_stopped() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let main = tempfile::tempdir().unwrap();
    let distro = tempfile::tempdir().unwrap();
    fs::write(main.path().join("s1.jsonl"), format!("{}\n", line("a", "C:/x"))).unwrap();
    fs::write(distro.path().join("s2.jsonl"), format!("{}\n", line("b", "C:/x"))).unwrap();
    let runs = Arc::new(AtomicBool::new(true));
    let (open, root) = (runs.clone(), distro.path().to_path_buf());
    let mut s = CostScanner::new(vec![main.path().to_path_buf(), root.clone()]).with_gate(Arc::new(move |p| p != root || open.load(Ordering::Relaxed)));
    s.scan(NOW, "").unwrap();
    assert_eq!(s.ledger().len(), 2);

    runs.store(false, Ordering::Relaxed);
    fs::write(distro.path().join("s2.jsonl"), format!("{}\n{}\n", line("b", "C:/x"), line("c", "C:/x"))).unwrap();
    let stats = s.scan(NOW, "").unwrap();
    assert_eq!((stats.roots_read, stats.files_read, s.ledger().len()), (1, 0, 2));

    runs.store(true, Ordering::Relaxed);
    let stats = s.scan(NOW, "").unwrap();
    assert_eq!((stats.files_read, s.ledger().len()), (1, 3), "nur das Neue, nicht alles von vorn");
}
