//! Der Schein über den Agentenfenstern (`deck_core::status_glow`): je Agent mit bekanntem
//! Zustand ein durchklickbares Fenster direkt ÜBER seinem Terminal, das den Zustand von den
//! Kanten nach innen leuchten lässt. Geplant in `crate::group_shadow::ShadowWatch::step`,
//! gezeigt im Rahmen-Thread (`crate::border_layers::start`).
//!
//! Je Agent ein eigenes Fenster: der Schein muss mit seinem Fenster hinter einem fremden
//! verschwinden.

use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use deck_core::arrange::Area;
use deck_core::group_shadow::{mostly_overlaps, shifted};
use deck_core::status_glow::{fade_alpha, fades_in_over, render_glow};
use deck_win::foreground_watch::Waker;
use deck_win::shadow_window::ShadowWindow;
use deck_win::{Hwnd, Rect};

use crate::applog::note;

/// Der Schein über einem Agentenfenster.
#[derive(Clone, Debug, PartialEq)]
pub struct Glow {
    pub hwnd: Hwnd,
    /// Die Kachel bis an die Naht (`deck_core::status_glow::glow_area`).
    pub rect: Area,
    pub rgb: u32,
    /// 1 = voll; ein ruhender Agent leuchtet schwächer.
    pub strength: f64,
    /// Weite nach innen in Pixeln (`deck_core::status_glow::glow_px`).
    pub blur: i64,
    pub scale: f64,
}

impl Glow {
    fn area(&self) -> Rect {
        let r = self.rect;
        Rect::new(r.0 as i32, r.1 as i32, r.2 as i32, r.3 as i32)
    }

    /// Ist `next` dasselbe Bild, nur verschoben? Dann zieht es mit.
    fn moves_to(&self, next: &Glow) -> bool {
        (self.rgb, self.strength, self.blur, self.scale) == (next.rgb, next.strength, next.blur, next.scale)
            && shifted(&[self.rect], &[next.rect]).is_some()
    }

    fn image(&self) -> Vec<u8> {
        let (w, h) = (self.rect.2 - self.rect.0, self.rect.3 - self.rect.1);
        render_glow(w, h, self.blur, self.scale, self.rgb, self.strength)
    }
}

/// Die Agentenfenster mit Schein: nur vor einem Klick auf sie wird gewartet.
static GLOWING: Mutex<Vec<Hwnd>> = Mutex::new(Vec::new());
/// Das Fenster, dessen Schein der Rahmen-Thread über alle heben soll.
static LIFT: AtomicIsize = AtomicIsize::new(0);
static WAKER: OnceLock<Waker> = OnceLock::new();
/// Zählt erledigte Anhebungen; darauf wartet [`lift_before`].
static LIFTS: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
/// So lange hält ein Klick höchstens an, bis der Schein oben liegt.
const LIFT_WAIT: Duration = Duration::from_millis(30);
/// Kommt das Fenster so lange nicht nach vorn, sinkt der Schein wieder an seinen Platz.
const LIFT_HOLD: Duration = Duration::from_millis(500);
/// So lange bleibt er oben, nachdem es vorn ist: Windows Terminal hebt sich nach dem
/// Aktivieren einige Millisekunden später noch einmal selbst über alle gewöhnlichen.
const LIFT_SETTLE: Duration = Duration::from_millis(150);

/// Aus dem Rahmen-Thread: so wird er für [`lift_before`] geweckt.
pub fn set_waker(waker: Waker) {
    let _ = WAKER.set(waker);
}

/// Den Rahmen-Thread sofort einen Blick tun lassen, von jedem Thread aus.
pub fn wake() {
    if let Some(waker) = WAKER.get() {
        waker.wake();
    }
}

/// Kurz bevor `hwnd` nach vorn kommt (Mausklick, `deck_win::focus::focus_window`): den
/// Schein über alle Fenster heben. Sonst liegt das Terminal einen Augenblick über ihm, bis
/// der Rahmen-Thread vom Vordergrundwechsel erfährt, und der Schein flackert.
pub fn lift_before(hwnd: Hwnd) {
    let Some(waker) = WAKER.get() else { return };
    if !GLOWING.lock().is_ok_and(|g| g.contains(&hwnd)) {
        return;
    }
    let (lock, done) = &LIFTS;
    let Ok(seen) = lock.lock() else { return };
    let before = *seen;
    LIFT.store(hwnd.0, Ordering::SeqCst);
    waker.wake();
    let _ = done.wait_timeout_while(seen, LIFT_WAIT, |n| *n == before);
}

/// Welche Rolle ein Scheinfenster gerade spielt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    /// Zeigt den gültigen Zustand.
    Current,
    /// Ein älterer Schein, über den der gültige gerade einblendet; geht, sobald der deckt.
    Under,
    /// Blendet aus und geht dann.
    Leaving,
}

/// Ein gezeigtes Scheinfenster samt laufender Blende.
struct Lit {
    window: ShadowWindow,
    glow: Glow,
    role: Role,
    from: u8,
    to: u8,
    since: Instant,
    alpha: u8,
    /// Über alle Fenster gehoben ([`lift_before`]).
    lifted: bool,
}

impl Lit {
    /// Das Fenster für den Vorrat: unsichtbar und wieder unter den gewöhnlichen.
    fn retire(mut self) -> ShadowWindow {
        if self.lifted {
            let _ = self.window.set_topmost(false);
        }
        self.window.hide();
        self.window
    }

    fn fade_to(&mut self, to: u8, now: Instant) {
        (self.from, self.to, self.since) = (self.alpha, to, now);
    }

    /// Die Blende ein Bild weiterführen. `true`, solange sie läuft.
    fn step(&mut self, now: Instant) -> bool {
        let alpha = fade_alpha(now.duration_since(self.since).as_secs_f64() * 1000.0, self.from, self.to);
        if alpha != self.alpha && self.window.set_alpha(alpha).is_ok() {
            self.alpha = alpha;
        }
        self.alpha != self.to
    }
}

/// Der Schein eines Agentenfensters: seine Fenster von unten nach oben, höchstens eines
/// davon [`Role::Current`].
#[derive(Default)]
struct Slot {
    layers: Vec<Lit>,
    /// Das Fenster liegt neu: das nächste Bild erscheint sofort, wie Ring und Schatten.
    sudden: bool,
    /// Seit wann der Schein über allen Fenstern liegt.
    lifted_at: Option<Instant>,
}

impl Slot {
    fn current(&self) -> Option<&Lit> {
        self.layers.iter().find(|l| l.role == Role::Current)
    }

    /// Alles Übrige blendet aus.
    fn let_go(&mut self, now: Instant) {
        for lit in self.layers.iter_mut().filter(|l| l.role != Role::Leaving) {
            lit.role = Role::Leaving;
            lit.fade_to(0, now);
        }
    }

    /// Liegen die Fenster in ihrer Folge direkt vor `hwnd`?
    fn stacked_on(&self, hwnd: Hwnd) -> bool {
        let mut below = hwnd;
        for lit in &self.layers {
            if !lit.window.is_in_front_of(below) {
                return false;
            }
            below = lit.window.hwnd();
        }
        true
    }

    /// Die Fenster von unten nach oben direkt vor `hwnd` legen.
    fn restack_on(&mut self, hwnd: Hwnd) {
        let mut below = hwnd;
        for lit in &mut self.layers {
            let slot = lit.window.slot_in_front_of(below);
            let _ = lit.window.restack(slot);
            below = lit.window.hwnd();
        }
    }
}

/// Die Scheinfenster, eines je Agentenfenster mit Schein, jedes direkt davor. Ein neuer
/// Schein, ein Farbwechsel und ein Schein, der geht, blenden über (`deck_core::status_glow::FADE_MS`),
/// ohne dass der Rand dabei einknickt (`deck_core::status_glow::fades_in_over`).
#[derive(Default)]
pub struct GlowLayer {
    slots: HashMap<Hwnd, Slot>,
    spare: Vec<ShadowWindow>,
    failed: bool,
}

/// So viele ungenutzte Scheinfenster bleiben für die nächste Blende liegen.
const SPARE: usize = 4;

impl GlowLayer {
    /// Die Fenster auf den Stand von `glows` bringen. Gemalt wird nur, was sich geändert
    /// hat; das Bild eines geschlossenen oder minimierten Fensters blendet aus. `sudden`:
    /// alles gilt im selben Bild, ohne Blende (unter dem Standbild beim Holen und Verstecken).
    pub fn apply(&mut self, glows: &[Glow], sudden: bool) {
        let now = Instant::now();
        for (hwnd, slot) in self.slots.iter_mut() {
            if !glows.iter().any(|g| g.hwnd == *hwnd) {
                if sudden {
                    self.spare.extend(slot.layers.drain(..).map(Lit::retire));
                } else {
                    slot.let_go(now);
                }
            }
        }
        for glow in glows {
            let slot = self.slots.entry(glow.hwnd).or_default();
            let sudden = std::mem::take(&mut slot.sudden) || sudden;
            if slot.current().is_some_and(|c| c.glow == *glow) {
                if sudden {
                    let rest: Vec<Lit> = slot.layers.extract_if(.., |l| l.role != Role::Current).collect();
                    self.spare.extend(rest.into_iter().map(Lit::retire));
                    if let Some(c) = slot.layers.first_mut() {
                        c.fade_to(255, now);
                        c.since = now - std::time::Duration::from_secs(1);
                    }
                }
                continue;
            }
            let rect = glow.area();
            if let Some(lit) = slot.layers.iter_mut().find(|l| l.role == Role::Current).filter(|c| c.glow.moves_to(glow)) {
                let under = lit.window.slot_in_front_of(glow.hwnd);
                if lit.window.move_to(rect, under).is_ok() {
                    lit.glow = glow.clone();
                    let rest: Vec<Lit> = slot.layers.extract_if(.., |l| l.role != Role::Current).collect();
                    self.spare.extend(rest.into_iter().map(Lit::retire));
                    continue;
                }
            }
            // Ohne Blende ersetzt das neue Bild das alte im selben Fenster: kein Bild ohne Schein.
            if sudden && let Some(i) = slot.layers.iter().position(|l| l.role == Role::Current) {
                let lit = &mut slot.layers[i];
                let under = lit.window.slot_in_front_of(glow.hwnd);
                if lit.window.show_faded(rect, &glow.image(), under, 255).is_ok() {
                    lit.glow = glow.clone();
                    lit.alpha = 255;
                    lit.fade_to(255, now);
                    let kept = slot.layers.remove(i);
                    self.spare.extend(slot.layers.drain(..).map(Lit::retire));
                    slot.layers.push(kept);
                    continue;
                }
            }
            let Some(mut window) = self.spare.pop().map(Ok).or_else(|| Some(ShadowWindow::new_glow())).and_then(|w| {
                w.map_err(|e| {
                    if !self.failed {
                        self.failed = true;
                        note(format!("Schein nicht verfügbar: {e}"));
                    }
                })
                .ok()
            }) else {
                continue;
            };
            let old = slot.current().map(|c| c.glow.strength);
            let over = sudden || old.is_none_or(|o| fades_in_over(o, glow.strength));
            // Darüber: direkt vor das oberste Fenster des Scheins. Darunter: direkt vor das Terminal.
            let base = if over { slot.layers.last().map_or(glow.hwnd, |l| l.window.hwnd()) } else { glow.hwnd };
            let start = if sudden || !over { 255 } else { 0 };
            let behind = window.slot_in_front_of(base);
            match window.show_faded(rect, &glow.image(), behind, start) {
                Ok(()) => {
                    if sudden {
                        self.spare.extend(slot.layers.drain(..).map(Lit::retire));
                    }
                    for lit in slot.layers.iter_mut() {
                        match (lit.role, over) {
                            // Bleibt voll stehen, bis der neue ihn deckt.
                            (Role::Current, true) => {
                                lit.role = Role::Under;
                                lit.fade_to(lit.alpha, now);
                            }
                            (Role::Current | Role::Under, false) => {
                                lit.role = Role::Leaving;
                                lit.fade_to(0, now);
                            }
                            _ => {}
                        }
                    }
                    let lit = Lit { window, glow: glow.clone(), role: Role::Current, from: start, to: 255, since: now, alpha: start, lifted: false };
                    if over {
                        slot.layers.push(lit);
                    } else {
                        slot.layers.insert(0, lit);
                    }
                }
                Err(e) => {
                    self.spare.push(window);
                    if !self.failed {
                        self.failed = true;
                        note(format!("Schein: {e}"));
                    }
                }
            }
        }
        let lit = self.slots.iter().filter(|(_, s)| s.current().is_some()).map(|(h, _)| *h).collect();
        if let Ok(mut g) = GLOWING.lock() {
            *g = lit;
        }
    }

    /// Im Rahmen-Thread, gleich nach dem Aufwachen: einen verlangten Schein über alle
    /// Fenster heben und [`lift_before`] freigeben.
    pub fn take_lift(&mut self) {
        let hwnd = Hwnd(LIFT.swap(0, Ordering::SeqCst));
        if hwnd.0 == 0 {
            return;
        }
        if let Some(slot) = self.slots.get_mut(&hwnd) {
            // Von unten nach oben: jedes kommt an die Spitze, die Folge bleibt.
            for lit in slot.layers.iter_mut() {
                if lit.window.set_topmost(true).is_ok() {
                    lit.lifted = true;
                }
            }
            if slot.layers.iter().any(|l| l.lifted) {
                slot.lifted_at = Some(Instant::now());
            }
        }
        let (lock, done) = &LIFTS;
        if let Ok(mut n) = lock.lock() {
            *n += 1;
        }
        done.notify_all();
    }

    /// Liegt gerade ein Schein über allen Fenstern ([`lift_before`])?
    pub fn any_lifted(&self) -> bool {
        self.slots.values().any(|s| s.lifted_at.is_some())
    }

    /// Jede laufende Blende ein Bild weiter; ausgeblendete und verdeckte Fenster kommen
    /// zurück in den Vorrat. `true`, solange noch etwas blendet.
    pub fn animate(&mut self) -> bool {
        let now = Instant::now();
        let mut busy = false;
        for slot in self.slots.values_mut() {
            for lit in slot.layers.iter_mut() {
                busy |= lit.step(now);
            }
            let covered = slot.current().is_some_and(|c| c.alpha == 255);
            let gone: Vec<Lit> =
                slot.layers.extract_if(.., |l| (l.role == Role::Leaving && l.alpha == 0) || (l.role == Role::Under && covered)).collect();
            self.spare.extend(gone.into_iter().map(Lit::retire));
        }
        self.slots.retain(|_, s| !s.layers.is_empty() || s.sudden);
        self.spare.truncate(SPARE);
        busy
    }

    /// Vor dem Neumalen: jedes Bild, dessen Fenster woanders liegt und das nicht einfach
    /// mitziehen kann, sofort wegnehmen, wie `crate::border_layers::RingLayer::hide_stale`.
    /// Liegt es größtenteils noch richtig, ersetzt es das neue Bild ohne Blende.
    pub fn hide_stale(&mut self, glows: &[Glow]) {
        for glow in glows {
            let Some(slot) = self.slots.get_mut(&glow.hwnd) else { continue };
            let Some(old) = slot.current().filter(|old| old.glow.rect != glow.rect && !old.glow.moves_to(glow)).map(|o| o.glow.rect) else {
                continue;
            };
            slot.sudden = true;
            if !mostly_overlaps(old, glow.rect) {
                self.spare.extend(slot.layers.drain(..).map(Lit::retire));
                slot.lifted_at = None;
            }
        }
    }

    /// Liegt jeder Schein noch direkt vor seinem Fenster? Ein Klick holt das Terminal nach
    /// vorn und damit über seinen Schein. Ein gehobener Schein sinkt, sobald sein Fenster
    /// vorn ist (`fg`, nach [`LIFT_SETTLE`]), oder nach [`LIFT_HOLD`].
    pub fn keep_in_front(&mut self, fg: Option<Hwnd>) {
        for (hwnd, slot) in self.slots.iter_mut() {
            if let Some(at) = slot.lifted_at {
                if at.elapsed() < if fg == Some(*hwnd) { LIFT_SETTLE } else { LIFT_HOLD } {
                    continue;
                }
                slot.lifted_at = None;
                for lit in slot.layers.iter_mut().filter(|l| l.lifted) {
                    lit.lifted = false;
                    let _ = lit.window.set_topmost(false);
                }
            }
            if !slot.stacked_on(*hwnd) {
                slot.restack_on(*hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_image_at_another_place_is_moved_instead_of_painted() {
        let a = Glow { hwnd: Hwnd(5), rect: (100, 100, 300, 200), rgb: 0x4F86C6, strength: 1.0, blur: 28, scale: 1.0 };
        assert!(a.moves_to(&Glow { rect: (500, 100, 700, 200), ..a.clone() }));
        assert!(!a.moves_to(&Glow { strength: 0.6, ..a.clone() }));
        assert!(!a.moves_to(&Glow { rgb: 0x4FA36A, ..a.clone() }));
        assert!(!a.moves_to(&Glow { rect: (500, 100, 800, 200), ..a.clone() }), "andere Größe");
    }
}
