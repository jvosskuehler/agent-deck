//! Zeigt, was `crate::group_shadow` plant: je Gruppe ein Schattenfenster, je Agent ein
//! Ring dahinter und ein Schein davor (`crate::status_glow`). Alles rohe Win32-Fenster aus
//! `deck_win::shadow_window`; sie und ihre Nachrichtenpumpe gehören dem Thread aus [`start`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use deck_core::arrange::Area;
use deck_core::group_shadow::{bounds, mostly_overlaps, render, render_ring};
use deck_win::effects::Desktop;
use deck_win::foreground_watch::ForegroundWatch;
use deck_win::shadow_window::ShadowWindow;
use deck_win::{Hwnd, Rect};

use crate::applog::note;
use crate::group_shadow::{Plan, Ring, ShadowWatch, statuses};
use crate::seen_by_use::UseWatch;
use crate::status_glow::GlowLayer;
use crate::wt_host::{FrameHold, HostMap};

/// So oft wird hingeschaut: ein Blick zählt alle Fenster.
const WATCH: Duration = Duration::from_millis(60);
/// Solange sich etwas bewegt, wird in jedem Bild nachgesehen, was vorn ist. In Ruhe genügt
/// [`WATCH`]: Klicks und Lageänderungen wecken die Schleife ohnehin sofort.
const FRAME: Duration = Duration::from_millis(16);
/// So lange nach einer Änderung wird in jedem Bild nachgeschaut: ein Terminal, das auf einen
/// Monitor mit anderer Skalierung zieht, setzt seine Größe danach noch ein paarmal selbst,
/// und wer ein Fenster zieht, soll den Rand dicht am Fenster sehen.
const FOLLOW: Duration = Duration::from_millis(1500);

/// Wie oft Ringe und Schatten schon hingeschaut und nachgezogen haben. `None`, solange es
/// sie nicht gibt (der Rahmen-Thread läuft nicht, etwa in Tests): dann
/// wartet niemand auf sie.
static PASSES: AtomicU64 = AtomicU64::new(0);
static FOLLOWING: AtomicBool = AtomicBool::new(false);
/// Gesetzt, solange das Standbild beim Holen und Verstecken liegt ([`catch_up`]): der
/// Schein wechselt dann im selben Bild. Blendete er, liefe er dem Block hinterher.
static SUDDEN: AtomicBool = AtomicBool::new(false);

/// Aus dem Rahmen-Thread: es gibt Ringe und Schatten, die nachziehen.
fn mark_following() {
    FOLLOWING.store(true, Ordering::SeqCst);
}

/// Aus dem Rahmen-Thread: ein Durchgang (hinschauen, nachziehen) ist fertig.
fn mark_pass() {
    PASSES.fetch_add(1, Ordering::SeqCst);
}

/// Unter dem Schleier des Decks ([`deck_win::together::BeforeLift`]): `hold` freigeben und
/// warten, bis Ringe und Schatten der neuen Lage gefolgt sind, höchstens [`CATCH_UP_MAX`].
/// Zwei Durchgänge: der erste kann noch vor der Freigabe begonnen haben.
pub fn catch_up(hold: &AtomicBool, wait: &dyn Fn(Duration)) {
    SUDDEN.store(true, Ordering::SeqCst);
    let seen = PASSES.load(Ordering::SeqCst);
    hold.store(false, Ordering::SeqCst);
    if FOLLOWING.load(Ordering::SeqCst) {
        let until = Instant::now() + CATCH_UP_MAX;
        while PASSES.load(Ordering::SeqCst) < seen + 2 && Instant::now() < until {
            wait(Duration::from_millis(4));
        }
    }
    SUDDEN.store(false, Ordering::SeqCst);
}

/// So lange hält das Nachziehen den Schleier höchstens auf: frisch gemalte Ringe und
/// Schatten eines ganzen Blocks brauchen gemessen um 100 ms.
const CATCH_UP_MAX: Duration = Duration::from_millis(400);

/// Den Rahmen-Thread starten. Lassen sich die Fenster nicht anlegen, gibt es keinen Rand
/// (einmal ins Log), das Deck läuft weiter.
pub fn start(desktop: Arc<dyn Desktop>, hosts: HostMap, hold: FrameHold) {
    let run = move || {
        // Ringe, Schatten und Schein sollen auch unter Last im selben Bild folgen.
        deck_win::thread_priority::raise_current();
        let mut watch = ShadowWatch::new(desktop.clone(), hosts, statuses());
        watch.filled = crate::wt_gap::filled();
        let (mut shadows, mut rings, mut glows) = (ShadowLayer::default(), RingLayer::default(), GlowLayer::default());
        let mut seen_at = Instant::now();
        let mut follow_until = Instant::now();
        let mut was_held = false;
        let mut seen_fg = None;
        let mut using = UseWatch::default();
        // Weckt die Schleife, sobald ein Klick ein Terminal über seinen Schein holt: so liegt
        // der Schein wieder davor, bevor die DWM das nächste Bild zeigt.
        let woken = ForegroundWatch::new(deck_core::wt::WINDOW_CLASS).map_err(|e| note(format!("Vordergrund-Haken fehlt, Schein folgt im Takt: {e}"))).ok();
        if let Some(w) = &woken {
            crate::status_glow::set_waker(w.waker());
            deck_win::focus::before_focus(crate::status_glow::lift_before);
        }
        let mut raised = false;
        let mut moved = false;
        mark_following();
        loop {
            deck_win::frame_window::pump_messages();
            let fg = deck_win::focus::foreground_hwnd();
            let mut now_seen = false;
            if std::mem::take(&mut raised) || fg != seen_fg {
                seen_fg = fg;
                glows.keep_in_front(fg);
                // Ein fertiger Agent kam nach vorn: sein Schein blendet sofort aus, und der
                // Takt des Decks zieht gleich nach, statt bis zu 400 ms später.
                now_seen = watch.saw(fg);
                if now_seen {
                    crate::poll::wake();
                }
                // Ringe und Schatten liegen hinter ihrem Fenster, das eben gestiegen sein kann.
                let z = desktop.z_order();
                rings.keep_behind(&z);
                shadows.keep_behind(&z);
            }
            let unread = watch.unread(fg).map(str::to_string);
            if using.look(fg.filter(|_| unread.is_some()))
                && let Some(slot) = unread
            {
                now_seen |= watch.saw(fg);
                crate::seen_by_use::report(slot);
            }
            // Solange das Deck Fenster umlegt, wird gewartet; danach sofort nachgezogen.
            let held = hold.load(Ordering::SeqCst);
            let released = std::mem::replace(&mut was_held, held) && !held;
            let moved_now = std::mem::take(&mut moved);
            if !held && (released || now_seen || moved_now || Instant::now() < follow_until || seen_at.elapsed() >= WATCH) {
                seen_at = Instant::now();
                if released {
                    // Wer unter dem Vorhang wartet ([`catch_up`]), braucht gleich den nächsten Durchgang.
                    follow_until = follow_until.max(seen_at + WATCH * 2);
                }
                let sudden = SUDDEN.load(Ordering::SeqCst);
                if watch.step() {
                    // Erst alles weg, was neu gemalt werden muss, dann malen: der alte Rand
                    // bleibt nicht stehen, während die neuen entstehen.
                    rings.hide_stale(&watch.rings);
                    shadows.hide_stale(&watch.plans);
                    glows.hide_stale(&watch.glows);
                    // Der Schein zuerst: er fällt am meisten auf, wenn er fehlt, und der
                    // Schatten der Gruppe braucht am längsten.
                    glows.apply(&watch.glows, sudden);
                    rings.apply(&watch.rings);
                    shadows.apply(&watch.plans);
                    follow_until = Instant::now() + FOLLOW;
                } else if sudden {
                    glows.apply(&watch.glows, true);
                }
                let z = desktop.z_order();
                rings.keep_behind(&z);
                shadows.keep_behind(&z);
                glows.keep_in_front(fg);
                mark_pass();
            }
            if glows.any_lifted() {
                glows.keep_in_front(fg);
            }
            let fading = glows.animate();
            match &woken {
                // Während einer Blende im Takt des Bildschirms: ein Schlaf von 16 ms wird
                // unter Windows zu 31 ms, die Blende liefe dann in halben Schritten.
                Some(w) => {
                    if fading {
                        deck_win::region::wait_frame();
                    }
                    let quiet = !held && !glows.any_lifted() && Instant::now() >= follow_until;
                    let got = w.wait(match (fading, quiet) {
                        (true, _) => Duration::ZERO,
                        (_, true) => WATCH,
                        _ => FRAME,
                    });
                    (raised, moved) = (got.foreground, got.moved);
                    glows.take_lift();
                }
                None => std::thread::sleep(FRAME),
            }
        }
    };
    std::thread::Builder::new().name("agent-border".into()).spawn(run).ok();
}

/// Die Schattenfenster, eines je Gruppe. Gezeichnet wird nur, was sich geändert hat.
#[derive(Default)]
pub struct ShadowLayer {
    windows: Vec<ShadowWindow>,
    shown: Vec<Plan>,
    failed: bool,
}

impl ShadowLayer {
    /// Die Fenster auf den Stand von `plans` bringen.
    pub fn apply(&mut self, plans: &[Plan]) {
        while self.windows.len() < plans.len() {
            match ShadowWindow::new() {
                Ok(w) => self.windows.push(w),
                Err(e) => {
                    self.fail(format!("Gruppenschatten nicht verfügbar: {e}"));
                    break;
                }
            }
        }
        for (i, window) in self.windows.iter_mut().enumerate() {
            let Some(plan) = plans.get(i) else {
                window.hide();
                continue;
            };
            let old = self.shown.get(i);
            let place = bounds(&plan.rects, &plan.look).map(|b| (b, Rect::new(b.0 as i32, b.1 as i32, b.2 as i32, b.3 as i32)));
            let done = if old.is_some_and(|o| o.rects == plan.rects && o.look == plan.look) {
                // Dieselbe Lage, nur ein anderes Fenster ist jetzt das unterste.
                window.restack(plan.below)
            } else {
                let paint = |window: &mut ShadowWindow, b: Area, rect: Rect| {
                    window.show(rect, &render(&plan.rects, &[], b, &plan.look), plan.below)
                };
                match place {
                    Some((b, rect)) if old.is_some_and(|o| o.moves_to(plan)) => {
                        window.move_to(rect, plan.below).or_else(|_| paint(window, b, rect))
                    }
                    Some((b, rect)) => paint(window, b, rect),
                    None => Ok(()),
                }
            };
            if let Err(e) = done
                && !self.failed
            {
                self.failed = true;
                note(format!("Gruppenschatten: {e}"));
            }
        }
        self.shown = plans.to_vec();
    }

    /// Vor dem Neumalen: jeden Schatten, dessen Gruppe anders liegt und nicht einfach
    /// mitziehen kann, sofort wegnehmen. Malen und Hochladen dauern; so lange stünde er
    /// sonst noch dort, wo die Fenster eben waren (etwa auf dem alten Monitor).
    pub fn hide_stale(&mut self, plans: &[Plan]) {
        for (i, (window, old)) in self.windows.iter_mut().zip(&self.shown).enumerate() {
            if plans.get(i).is_some_and(|p| old.stale_in(p)) {
                window.hide();
            }
        }
    }

    /// Liegt jedes Schattenfenster noch direkt hinter seinem Fenster? Ein Klick auf ein
    /// anderes Programm und zurück kann die Folge ändern, ohne dass sich ein Plan ändert.
    pub fn keep_behind(&mut self, z: &[Hwnd]) {
        for (window, plan) in self.windows.iter_mut().zip(&self.shown) {
            let at = |h: Hwnd| z.iter().position(|x| *x == h);
            // Direkt dahinter oder eins weiter: dazwischen darf der Ring des Fensters liegen.
            if let (Some(own), Some(below)) = (at(window.hwnd()), at(plan.below))
                && !(below + 1..=below + 2).contains(&own)
            {
                let _ = window.restack(plan.below);
            }
        }
    }

    fn fail(&mut self, text: String) {
        if !self.failed {
            self.failed = true;
            note(text);
        }
    }
}

/// Die Ringfenster, eines je Agentenfenster, jedes direkt hinter seinem Fenster.
#[derive(Default)]
pub struct RingLayer {
    windows: HashMap<Hwnd, (ShadowWindow, Option<Ring>)>,
    failed: bool,
}

impl RingLayer {
    /// Die Fenster auf den Stand von `rings` bringen. Gezeichnet wird nur, was sich
    /// geändert hat; der Ring eines geschlossenen oder minimierten Fensters verschwindet.
    pub fn apply(&mut self, rings: &[Ring]) {
        self.windows.retain(|h, _| rings.iter().any(|r| r.hwnd == *h));
        for ring in rings {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.windows.entry(ring.hwnd) {
                match ShadowWindow::new() {
                    Ok(w) => {
                        slot.insert((w, None));
                    }
                    Err(e) => {
                        self.fail(format!("Statusrand nicht verfügbar: {e}"));
                        continue;
                    }
                }
            }
            let Some((window, shown)) = self.windows.get_mut(&ring.hwnd) else { continue };
            if shown.as_ref() == Some(ring) {
                continue;
            }
            let rect = ring.area();
            let paint = |window: &mut ShadowWindow| {
                window.show(rect, &render_ring(i64::from(rect.width()), i64::from(rect.height()), ring.width, ring.paint), ring.hwnd)
            };
            let done = if shown.as_ref().is_some_and(|s| s.moves_to(ring)) {
                window.move_to(rect, ring.hwnd).or_else(|_| paint(window))
            } else {
                paint(window)
            };
            match done {
                Ok(()) => *shown = Some(ring.clone()),
                Err(e) => self.fail(format!("Statusrand: {e}")),
            }
        }
    }

    /// Vor dem Neumalen: jeden Ring, dessen Fenster woanders liegt und der nicht einfach
    /// mitziehen kann (neue Größe, andere Skalierung), sofort wegnehmen, wie
    /// [`ShadowLayer::hide_stale`]. Liegt er größtenteils noch richtig, übermalt ihn das
    /// neue Bild im selben Fenster.
    pub fn hide_stale(&mut self, rings: &[Ring]) {
        for ring in rings {
            let Some((window, shown)) = self.windows.get_mut(&ring.hwnd) else { continue };
            if let Some(carried) = shown.as_ref().filter(|old| old.rect != ring.rect).and_then(|old| old.carried_to(ring))
                && window.move_to(ring.area(), ring.hwnd).is_ok()
            {
                *shown = Some(carried);
                continue;
            }
            if shown.as_ref().is_some_and(|old| old.rect != ring.rect && !old.moves_to(ring) && !mostly_overlaps(old.rect, ring.rect)) {
                window.hide();
                // Ohne Bild kann er nicht mehr nur verschoben werden.
                *shown = None;
            }
        }
    }

    /// Liegt jeder Ring noch direkt hinter seinem Fenster?
    pub fn keep_behind(&mut self, z: &[Hwnd]) {
        let at = |h: Hwnd| z.iter().position(|x| *x == h);
        for (hwnd, (window, _)) in self.windows.iter_mut() {
            if let (Some(own), Some(front)) = (at(window.hwnd()), at(*hwnd))
                && own != front + 1
            {
                let _ = window.restack(*hwnd);
            }
        }
    }

    fn fail(&mut self, text: String) {
        if !self.failed {
            self.failed = true;
            note(text);
        }
    }
}
