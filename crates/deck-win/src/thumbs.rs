//! Vorschaubilder: kleine Fenster, die ein LEBENDES, verkleinertes Bild eines anderen
//! Fensters zeigen. Eines hängt beim Ziehen eines Terminals am Mauszeiger
//! ([`ThumbId::Drag`]), eines steht als Vorschau neben einer Infokarte ([`ThumbId::Peek`]).
//!
//! Ein eigener Thread besitzt beide Fenster ([`crate::thumbs_window`]); Aufträge kommen
//! über einen Kanal. Darum blockiert kein Aufruf, und das Bild am Zeiger hängt nicht am
//! Takt der Oberfläche: solange sich etwas bewegt, läuft die Schleife einmal je
//! Bildschirmbild (`DwmFlush`), liest den Zeiger und legt das Fenster mit einem einzigen
//! `SetWindowPos`. Steht alles still, schläft sie am Kanal und sieht nur alle 100 ms nach
//! Fensternachrichten. Die Rechnung dazu steht in [`crate::thumbs_motion`].

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::frame_window::pump_messages;
use crate::guard;
use crate::thread_priority;
use crate::thumbs_motion::{Grip, Motion};
pub use crate::thumbs_motion::Fade;
use crate::thumbs_window::ThumbWindow;
use crate::types::{Hwnd, Rect};

/// Welches der beiden Vorschaubilder gemeint ist.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThumbId {
    /// Das Bild am Mauszeiger, solange ein Terminal gezogen wird.
    Drag,
    /// Die Vorschau neben einer Infokarte.
    Peek,
}

impl ThumbId {
    const fn index(self) -> usize {
        match self {
            ThumbId::Drag => 0,
            ThumbId::Peek => 1,
        }
    }
}

enum Cmd {
    Show { id: ThumbId, src: Hwnd, rect: Rect, ring_rgb: u32, ring_px: i32, alpha: u8 },
    Follow { id: ThumbId, size: (i32, i32), offset: (i32, i32) },
    Glide { id: ThumbId, rect: Rect, ms: u32, hide: bool, fade: Fade },
    Hide { id: ThumbId },
}

/// Die Lage beider Bilder, vom Thread nachgeführt, für [`Thumbs::rect`].
type Rects = Arc<Mutex<[Option<Rect>; 2]>>;

/// Griff auf den Thread, dem die Vorschaufenster gehören. Billig zu klonen, `Send + Sync`.
/// Der Thread endet, wenn der letzte Griff fällt.
#[derive(Clone)]
pub struct Thumbs {
    /// `None`: Eingriffe sind gesperrt, jeder Aufruf tut nichts.
    tx: Option<Sender<Cmd>>,
    rects: Rects,
}

/// Wer in Windows Animationen abgestellt hat, bekommt das Bild sofort am Ziel.
fn motion_ms(ms: u32) -> u32 {
    if crate::glide::animations_enabled() { ms } else { 0 }
}

impl Thumbs {
    /// Startet den besitzenden Thread („standby-thumbs“). In Tests oder wenn Eingriffe
    /// gesperrt sind ([`crate::forbid_effects`]), kommt ein Griff zurück, dessen Methoden
    /// nichts tun; ebenso, wenn der Thread nicht startet.
    pub fn start() -> Thumbs {
        let rects: Rects = Arc::default();
        if guard::check("thumbs").is_err() {
            return Thumbs { tx: None, rects };
        }
        let (tx, rx) = channel();
        let shared = rects.clone();
        let spawned = std::thread::Builder::new().name("standby-thumbs".into()).spawn(move || {
            // Eine Panik hier darf niemanden mitreißen: die Vorschau fällt dann aus, mehr nicht.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(rx, shared)));
        });
        Thumbs { tx: spawned.ok().map(|_| tx), rects }
    }

    /// Das Bild von `src` auf `rect` zeigen (Bildschirmpixel, das ÄUSSERE Rechteck samt
    /// Ring). `ring_rgb` (`0xRRGGBB`) umrandet das Bild `ring_px` breit. Beendet Folgen
    /// und Gleiten. Ist `src` kein Fenster, bleibt das Bild versteckt.
    pub fn show(&self, id: ThumbId, src: Hwnd, rect: Rect, ring_rgb: u32, ring_px: i32) {
        self.send(Cmd::Show { id, src, rect, ring_rgb, ring_px, alpha: 255 });
    }

    /// Das Bild von `src` wächst unsichtbar aus `from` heraus und blendet auf dem Weg nach
    /// `to` ein (`ms` Millisekunden, [`Fade::In`]). So kommt ein Fenster aus einer Marke.
    /// `ring`: Farbe und Breite wie bei [`Thumbs::show`].
    pub fn grow(&self, id: ThumbId, src: Hwnd, from: Rect, to: Rect, ring: (u32, i32), ms: u32) {
        let (ring_rgb, ring_px) = ring;
        self.send(Cmd::Show { id, src, rect: from, ring_rgb, ring_px, alpha: 0 });
        self.send(Cmd::Glide { id, rect: to, ms: motion_ms(ms), hide: false, fade: Fade::In });
    }

    /// Ab jetzt folgt das Bild in jedem Bildschirmbild dem Mauszeiger: obere linke Ecke
    /// bei `Zeiger + offset` (Bildschirmpixel), Größe `size`. Beendet ein Gleiten. Lag das
    /// Bild woanders oder war es anders groß, wechselt es in etwa 160 ms weich dorthin,
    /// während es dem Zeiger schon folgt. Ohne gezeigtes Bild passiert nichts.
    pub fn follow(&self, id: ThumbId, size: (i32, i32), offset: (i32, i32)) {
        self.send(Cmd::Follow { id, size, offset });
    }

    /// Nicht mehr folgen und in `ms` Millisekunden weich nach `rect` ziehen (Lage und
    /// Größe, kubisch auslaufend). `ms == 0` springt.
    pub fn glide(&self, id: ThumbId, rect: Rect, ms: u32) {
        self.send(Cmd::Glide { id, rect, ms: motion_ms(ms), hide: false, fade: Fade::None });
    }

    /// Wie [`Thumbs::glide`], am Ziel wird das Bild versteckt.
    pub fn glide_and_hide(&self, id: ThumbId, rect: Rect, ms: u32) {
        self.send(Cmd::Glide { id, rect, ms: motion_ms(ms), hide: true, fade: Fade::None });
    }

    /// Wie [`Thumbs::glide_and_hide`], dabei blendet das Bild in der zweiten Hälfte aus
    /// ([`Fade::Out`]). So schrumpft ein Fenster in eine Marke.
    pub fn shrink_away(&self, id: ThumbId, rect: Rect, ms: u32) {
        self.send(Cmd::Glide { id, rect, ms: motion_ms(ms), hide: true, fade: Fade::Out });
    }

    /// Das Bild sofort verstecken und bei DWM abmelden.
    pub fn hide(&self, id: ThumbId) {
        self.send(Cmd::Hide { id });
    }

    /// Wo das Bild gerade liegt (äußeres Rechteck), wenn es gezeigt wird. Kann ein
    /// Bildschirmbild hinterherhinken, und ein eben abgeschickter Auftrag ist noch nicht
    /// eingerechnet.
    pub fn rect(&self, id: ThumbId) -> Option<Rect> {
        self.rects.lock().ok()?[id.index()]
    }

    fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            // Empfänger weg heißt: der Thread ist ausgefallen. Dann eben ohne Vorschau.
            let _ = tx.send(cmd);
        }
    }
}

/// Ein Bild im Thread: sein Fenster (erst beim ersten Zeigen angelegt) und was es tut.
struct Slot {
    window: Option<ThumbWindow>,
    motion: Motion,
}

impl Slot {
    fn rect(&self) -> Option<Rect> {
        self.window.as_ref().and_then(ThumbWindow::rect)
    }

    fn hide(&mut self) {
        self.motion = Motion::Still;
        if let Some(w) = &mut self.window {
            w.hide();
        }
    }

    fn apply(&mut self, cmd: Cmd, now: Instant) {
        match cmd {
            Cmd::Show { src, rect, ring_rgb, ring_px, alpha, .. } => {
                self.motion = Motion::Still;
                if self.window.is_none() {
                    self.window = ThumbWindow::new().ok();
                }
                if let Some(w) = &mut self.window {
                    w.show(src, rect, ring_rgb, ring_px, alpha);
                }
            }
            Cmd::Follow { size, offset, .. } => {
                // Ohne Zeiger kein Ausgangspunkt: dann bleibt alles, wie es ist.
                if let (Some(current), Some(pointer)) = (self.rect(), pointer()) {
                    self.motion = self.motion.follow(Grip { size, offset }, current, pointer, now);
                }
            }
            Cmd::Glide { rect, ms, hide, fade, .. } => {
                if let Some(from) = self.rect() {
                    self.motion = Motion::Glide { from, to: rect, since: now, ms, hide, fade };
                }
            }
            Cmd::Hide { .. } => self.hide(),
        }
    }

    /// Ein Bildschirmbild weiter: die Lage für jetzt ausrechnen und das Fenster hinlegen.
    fn tick(&mut self, now: Instant, pointer: Option<(i32, i32)>) {
        if !self.motion.is_moving() {
            return;
        }
        let step = self.motion.step(now, pointer);
        self.motion = step.next;
        if let Some(w) = &mut self.window {
            if let Some(alpha) = step.alpha {
                w.set_alpha(alpha);
            }
            if let Some(rect) = step.rect {
                w.place(rect);
            }
        }
        if step.hide {
            self.hide();
        }
    }
}

fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: Zeiger auf eine lokale Variable.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

fn run(rx: Receiver<Cmd>, shared: Rects) {
    thread_priority::raise_current();
    let mut slots = [Slot { window: None, motion: Motion::Still }, Slot { window: None, motion: Motion::Still }];
    loop {
        let moving = slots.iter().any(|s| s.motion.is_moving());
        // Steht alles still, am Kanal schlafen statt Bilder zu zählen; die Frist hält die
        // Fensternachrichten in Fluss (Rundsendungen anderer Programme warten sonst).
        let first = if moving {
            match rx.try_recv() {
                Ok(cmd) => Some(cmd),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        let now = Instant::now();
        for cmd in first.into_iter().chain(rx.try_iter()) {
            let id = match &cmd {
                Cmd::Show { id, .. } | Cmd::Follow { id, .. } | Cmd::Glide { id, .. } | Cmd::Hide { id } => *id,
            };
            slots[id.index()].apply(cmd, now);
        }
        if slots.iter().any(|s| s.motion.is_moving()) {
            // Auf das nächste Bild von DWM warten und erst DANACH den Zeiger lesen: so ist
            // die Lage so frisch wie möglich, wenn DWM das folgende Bild zusammensetzt.
            // SAFETY: wartet nur, ohne Zeiger.
            if unsafe { DwmFlush() }.is_err() {
                std::thread::sleep(Duration::from_millis(4));
            }
            let (now, pointer) = (Instant::now(), pointer());
            for s in &mut slots {
                s.tick(now, pointer);
            }
        }
        if let Ok(mut rects) = shared.lock() {
            *rects = [slots[0].rect(), slots[1].rect()];
        }
        pump_messages();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_tests_the_handle_does_nothing_and_shows_nothing() {
        let thumbs = Thumbs::start();
        assert!(thumbs.tx.is_none(), "kein Thread, kein Fenster");
        thumbs.show(ThumbId::Drag, Hwnd(1), Rect::new(0, 0, 100, 100), 0x3B82F6, 2);
        thumbs.grow(ThumbId::Drag, Hwnd(1), Rect::new(0, 0, 10, 10), Rect::new(0, 0, 100, 100), (0x3B82F6, 2), 200);
        thumbs.shrink_away(ThumbId::Drag, Rect::new(0, 0, 10, 10), 200);
        thumbs.follow(ThumbId::Drag, (50, 50), (-25, 0));
        thumbs.glide_and_hide(ThumbId::Drag, Rect::new(0, 0, 10, 10), 0);
        thumbs.hide(ThumbId::Peek);
        assert_eq!(thumbs.rect(ThumbId::Drag), None);
    }

    #[test]
    fn the_handle_can_be_shared_between_threads() {
        fn shareable<T: Send + Sync + Clone>() {}
        shareable::<Thumbs>();
    }

    #[test]
    fn each_picture_has_its_own_place() {
        assert_ne!(ThumbId::Drag.index(), ThumbId::Peek.index());
    }
}
