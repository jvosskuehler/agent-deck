//! Wer die Tastatur bekommt, wenn der Agent vorn zugeht (Strg+Shift+W, Fensterkreuz, Kachel).
//!
//! Windows aktiviert dann das zuletzt BENUTZTE Fenster, nicht das nächste in der Z-Ordnung.
//! Nach „alle nach vorn“ (aktiviert keinen Agenten) ist das ein fremdes, und füllt es den
//! Schirm, liegen alle Agenten dahinter. Darum erbt der nächste frei liegende Agent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use deck_core::wt::{WINDOW_CLASS, slot_from_title};
use deck_win::effects::Desktop;
use deck_win::{Hwnd, Rect};

use crate::applog::note;
use crate::wt_host::{HostMap, WtHost};
use crate::wt_tiles::covers;

/// Takt, solange ein Agent vorn ist: so lange sieht man das fremde Fenster höchstens.
const WATCHING: Duration = Duration::from_millis(16);
/// Takt, solange etwas anderes vorn ist.
const IDLE: Duration = Duration::from_millis(100);
/// So oft wird der Erbe neu bestimmt, solange derselbe Agent vorn ist.
const REFRESH: Duration = Duration::from_millis(250);
/// So lange nach dem Schließen darf erst ein Fenster des Decks vorn sein (das Info-Fenster
/// in der freien Kachel, das gleich mit ihr geht), bevor das fremde kommt.
const OWN_FIRST: Duration = Duration::from_secs(1);

/// Die anderen Agenten, die kein fremdes Fenster verdeckt, von vorn nach hinten; der erste erbt.
fn heirs(desktop: &dyn Desktop, leaving: Hwnd, is_agent: impl Fn(&str) -> bool) -> Vec<Hwnd> {
    let agents: Vec<Hwnd> =
        desktop.class_windows(WINDOW_CLASS).into_iter().filter(|w| !w.minimized && is_agent(&w.title)).map(|w| w.hwnd).collect();
    let mut above: Vec<Rect> = Vec::new();
    let mut free = Vec::new();
    for (h, r) in desktop.solid_windows() {
        if !agents.contains(&h) {
            above.push(r);
        } else if h != leaving && !above.iter().any(|a| covers(a, &r)) {
            free.push(h);
        }
    }
    free
}

/// Bevor das Deck das Fenster `leaving` versteckt: ist es vorn, den Erben aktivieren.
pub fn hand_over(desktop: &dyn Desktop, leaving: Hwnd) {
    if desktop.foreground().is_some_and(|w| w.hwnd == leaving)
        && let Some(h) = heirs(desktop, leaving, |t| slot_from_title(Some(t)).is_some()).first()
    {
        let _ = desktop.focus(*h);
    }
}

struct Front {
    hwnd: Hwnd,
    heirs: Vec<Hwnd>,
    looked: Instant,
}

/// Für Fenster, die ohne das Deck zugehen: merkt sich zum Agenten vorn, wer sonst frei liegt,
/// und holt diese Agenten zurück, sobald stattdessen ein fremdes Fenster nach vorn kam.
pub struct HeirWatch {
    desktop: Arc<dyn Desktop>,
    hosts: HostMap,
    front: Option<Front>,
}

impl HeirWatch {
    pub fn new(desktop: Arc<dyn Desktop>, hosts: HostMap) -> HeirWatch {
        HeirWatch { desktop, hosts, front: None }
    }

    /// In jedem Takt mit dem Fenster vorn (`None` = gerade keins, mitten im Wechsel).
    pub fn look(&mut self, fg: Option<Hwnd>, now: Instant) {
        let Some(fg) = fg else { return };
        if let Some(f) = self.front.as_mut().filter(|f| f.hwnd == fg) {
            if now.duration_since(f.looked) >= REFRESH {
                f.looked = now;
                let next = heirs(self.desktop.as_ref(), fg, |t| WtHost::slot_of_title(&self.hosts, t).is_some());
                // Ging es während des Blicks zu, gilt der vorige: jetzt liegt schon alles anders.
                if self.desktop.foreground().is_some_and(|w| w.hwnd == fg) {
                    f.heirs = next;
                }
            }
            return;
        }
        let left = self.front.take();
        let Some(w) = self.desktop.foreground().filter(|w| w.hwnd == fg) else {
            self.front = left;
            return;
        };
        if w.class == WINDOW_CLASS && WtHost::slot_of_title(&self.hosts, &w.title).is_some() {
            self.enter(fg, now);
            return;
        }
        let Some(f) = left else { return };
        let gone = !self.desktop.is_alive(f.hwnd);
        if w.pid == std::process::id() {
            if gone && now.duration_since(f.looked) < OWN_FIRST {
                self.front = Some(f);
            }
            return;
        }
        // Was das Deck selbst versteckt (Reserve, Ablage), gibt den Fokus selbst zurück.
        if !gone || self.desktop.hidden_by_deck(f.hwnd) || now.duration_since(f.looked) > OWN_FIRST {
            return;
        }
        let open: Vec<Hwnd> = f.heirs.into_iter().filter(|h| self.desktop.is_alive(*h) && !self.desktop.is_minimized(*h)).collect();
        let Some((next, rest)) = open.split_first() else { return };
        // Das fremde Fenster liegt jetzt über allen: auch die übrigen wieder davor.
        for h in rest.iter().rev() {
            let _ = self.desktop.raise(*h);
        }
        let ok = matches!(self.desktop.focus(*next), Ok(true));
        note(format!("Agent vorn geschlossen: {} Agenten wieder vor {} geholt{}", open.len(), w.class, if ok { "" } else { ", Fokus ging nicht" }));
        // Wer geerbt hat, ist kein flüchtiges Fenster: ein zweites Strg+Shift+W gleich
        // danach vererbt wieder.
        self.enter(*next, now);
    }

    fn enter(&mut self, hwnd: Hwnd, now: Instant) {
        let heirs = heirs(self.desktop.as_ref(), hwnd, |t| WtHost::slot_of_title(&self.hosts, t).is_some());
        self.front = Some(Front { hwnd, heirs, looked: now });
    }
}

pub fn start(desktop: Arc<dyn Desktop>, hosts: HostMap) {
    std::thread::Builder::new()
        .name("focus-heir".into())
        .spawn(move || {
            let mut watch = HeirWatch::new(desktop, hosts);
            loop {
                watch.look(deck_win::focus::foreground_hwnd(), Instant::now());
                std::thread::sleep(if watch.front.is_some() { WATCHING } else { IDLE });
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeDesktop;
    use std::collections::BTreeMap;
    use std::sync::RwLock;

    const BROWSER: Hwnd = Hwnd(90);
    const LATER: Duration = Duration::from_millis(600);

    /// A1 bis A3 nebeneinander über einem bildschirmfüllenden Browser, A1 vorn.
    fn desk() -> Arc<FakeDesktop> {
        let d = Arc::new(FakeDesktop::default());
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 640, 1040), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(640, 0, 1280, 1040), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(1280, 0, 1920, 1040), false);
        browser(&d);
        for (h, t) in [(13, "A3"), (12, "A2"), (11, "A1")] {
            d.set_foreground(Hwnd(h), t, WINDOW_CLASS);
        }
        d
    }

    fn browser(d: &FakeDesktop) {
        d.set_foreground(BROWSER, "Browser", "Chrome_WidgetWin_1");
    }

    fn watch(d: &Arc<FakeDesktop>) -> HeirWatch {
        HeirWatch::new(d.clone(), Arc::new(RwLock::new(BTreeMap::from([("A".to_string(), "C:/r".to_string())]))))
    }

    fn close(d: &FakeDesktop, h: isize) {
        d.remove_wt(Hwnd(h));
        browser(d);
    }

    #[test]
    fn closing_the_agent_in_front_hands_the_keyboard_to_the_next_agent_not_to_the_browser() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        close(&d, 11);
        w.look(Some(BROWSER), t + LATER);
        assert_eq!(d.focused(), [Hwnd(12)]);
        assert_eq!(d.raised(), [Hwnd(13)], "auch A3 kommt wieder vor den Browser");
    }

    #[test]
    fn a_second_close_right_after_the_first_hands_over_again() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        close(&d, 11);
        let t = t + LATER;
        w.look(Some(BROWSER), t);
        // Windows hat A2 aktiviert, A3 liegt seit dem Heben vor dem Browser.
        d.set_foreground(Hwnd(12), "A2", WINDOW_CLASS);
        w.look(Some(Hwnd(12)), t + REFRESH);
        close(&d, 12);
        w.look(Some(BROWSER), t + REFRESH + Duration::from_millis(50));
        assert_eq!(d.focused(), [Hwnd(12), Hwnd(13)]);
    }

    #[test]
    fn going_to_the_browser_while_the_agent_stays_open_is_left_alone() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        browser(&d);
        w.look(Some(BROWSER), t + LATER);
        close(&d, 11);
        w.look(Some(BROWSER), t + LATER * 2);
        assert!(d.focused().is_empty());
    }

    #[test]
    fn agents_already_behind_the_browser_stay_there() {
        let d = desk();
        browser(&d);
        d.set_foreground(Hwnd(11), "A1", WINDOW_CLASS);
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        close(&d, 11);
        w.look(Some(BROWSER), t + LATER);
        assert!(d.focused().is_empty());
    }

    #[test]
    fn a_window_the_deck_hides_itself_has_no_heir() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(BROWSER), t);
        w.look(Some(Hwnd(11)), t + REFRESH);
        d.set_visible(Hwnd(11), false).unwrap();
        browser(&d);
        w.look(Some(BROWSER), t + REFRESH + Duration::from_millis(100));
        assert!(d.focused().is_empty());
    }

    #[test]
    fn closing_an_agent_right_after_clicking_into_it_still_hands_over() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(BROWSER), t);
        d.set_foreground(Hwnd(11), "A1", WINDOW_CLASS);
        w.look(Some(Hwnd(11)), t + LATER);
        close(&d, 11);
        w.look(Some(BROWSER), t + LATER + Duration::from_millis(250));
        assert_eq!(d.focused(), [Hwnd(12)]);
    }

    #[test]
    fn a_deck_window_that_comes_first_after_the_close_does_not_lose_the_heirs() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        d.remove_wt(Hwnd(11));
        d.set_foreground_own(Hwnd(70), "Info");
        let t = t + LATER;
        w.look(Some(Hwnd(70)), t);
        browser(&d);
        w.look(Some(BROWSER), t + Duration::from_millis(50));
        assert_eq!(d.focused(), [Hwnd(12)]);
    }

    #[test]
    fn going_from_a_deck_window_to_the_browser_later_is_left_alone() {
        let d = desk();
        let mut w = watch(&d);
        let t = Instant::now();
        w.look(Some(Hwnd(11)), t);
        d.remove_wt(Hwnd(11));
        d.set_foreground_own(Hwnd(70), "Deck");
        w.look(Some(Hwnd(70)), t + LATER);
        browser(&d);
        w.look(Some(BROWSER), t + LATER + OWN_FIRST * 2);
        assert!(d.focused().is_empty());
    }

    #[test]
    fn closing_through_the_deck_hands_over_only_from_the_agent_in_front() {
        let d = desk();
        hand_over(d.as_ref(), Hwnd(12));
        assert!(d.focused().is_empty(), "A2 ist nicht vorn");
        hand_over(d.as_ref(), Hwnd(11));
        assert_eq!(d.focused(), [Hwnd(12)]);
    }
}
