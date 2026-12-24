//! Form, Rand und Schatten des Panels (`deck_core::panel_skin`) auf den Bildschirm bringen,
//! und das Ein- und Ausklappen (`deck_core::panel_motion`).
//!
//! Das Panel-Fenster ist deckend, damit seine Schrift ClearType bekommt. Dieser Thread
//! schneidet es auf sein Inneres zu und hält direkt darunter ein Bildfenster mit runden
//! Ecken, Randlinie und Schatten. Er allein legt das Panel-Fenster, solange es zu sehen
//! ist: Lage, Größe, Ausschnitt und Bild ändern sich so in einem Zug, nie das Fenster
//! schon und die Form erst ein paar Millisekunden später.
//!
//! Gleiten: mit nichts hinter der Kante fahren Panel und Bild gemeinsam hinaus
//! ([`Motion::Move`], je Bild ein `DeferWindowPos`), sonst wandert nur die Form über den
//! stillstehenden Inhalt ([`Motion::Wipe`]).
//!
//! Ein eigener Thread, weil das Bildfenster an den Thread gebunden ist, der es anlegt,
//! und dessen Nachrichten abgeholt werden müssen.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use deck_core::dock::Area;
use deck_core::panel_motion::{Motion, Slide};
use deck_core::panel_skin::{Skin, Span, interior, render, shifted_image, shifted_spans, travel};
use deck_win::glide::{Glide, move_together};
use deck_win::shadow_window::ShadowWindow;
use deck_win::{Hwnd, Rect};

use crate::applog::note;
use crate::native;

/// Wo das Panel offen liegt, wie es aussieht und wie es gleitet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub rect: Area,
    pub skin: Skin,
    pub motion: Motion,
}

enum Cmd {
    Place(Look),
    Open { animate: bool },
    Close { animate: bool },
}

static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

fn send(cmd: Cmd) {
    if let Some(tx) = TX.get()
        && let Ok(tx) = tx.lock()
    {
        let _ = tx.send(cmd);
    }
}

/// Lage und Aussehen nachziehen (ohne Wirkung, wenn sich nichts geändert hat).
pub fn place(look: Look) {
    send(Cmd::Place(look));
}

pub fn open(animate: bool) {
    send(Cmd::Open { animate });
}

pub fn close(animate: bool) {
    send(Cmd::Close { animate });
}

/// Das Panel-Fenster sofort ganz wegschneiden: vor dem Zeigen, damit es nicht einen
/// Augenblick als volles Rechteck dasteht.
pub fn conceal(panel: isize) {
    let _ = deck_win::region::set_rows(Hwnd(panel), &[]);
}

pub fn start(panel: isize) {
    let (tx, rx) = channel();
    if TX.set(Mutex::new(tx)).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("panel-skin".into()).spawn(move || run(Hwnd(panel), &rx));
    if let Err(e) = spawned {
        note(format!("Panel-Form: Thread nicht gestartet ({e})"));
    }
}

fn run(panel: Hwnd, rx: &Receiver<Cmd>) {
    deck_win::thread_priority::raise_current();
    let mut stage = Stage::new(panel);
    let t0 = Instant::now();
    let ms = || t0.elapsed().as_secs_f64() * 1000.0;
    loop {
        if !stage.slide.moving() {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(cmd) => stage.take(cmd, ms()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        while let Ok(cmd) = rx.try_recv() {
            stage.take(cmd, ms());
        }
        stage.slide.step(ms());
        if let Some(paint) = stage.paint() {
            stage.show(&paint);
        }
        deck_win::frame_window::pump_messages();
        if stage.slide.moving() {
            deck_win::region::wait_frame();
        }
    }
}

/// Was als Nächstes auf den Bildschirm muss.
#[derive(Debug, PartialEq)]
enum Paint {
    /// Nichts zeigen: Ausschnitt leer, Bildfenster weg.
    Gone,
    /// Panel und Bild unverändert gemeinsam an `rect` + `offset` schieben.
    Glide { rect: Area, offset: (i32, i32) },
    /// Panel an `rect` + `offset` legen, Ausschnitt und Bild neu, beides zugeschnitten
    /// wie an `rect` (es gleitet danach dorthin).
    Enter { rect: Area, offset: (i32, i32) },
    /// Panel auf `rect`, Ausschnitt und Bild um `shift` verschoben neu legen.
    Wipe { rect: Area, shift: (i32, i32) },
}

/// Was zuletzt gelegt wurde: Aussehen und Verschiebung.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Painted {
    look: Look,
    offset: (i32, i32),
}

struct Stage {
    panel: Hwnd,
    window: Option<ShadowWindow>,
    look: Option<Look>,
    image: Vec<u8>,
    spans: Vec<Span>,
    /// Für welches Aussehen Bild und Ausschnitt gerechnet sind.
    drawn: Option<Skin>,
    slide: Slide,
    painted: Option<Painted>,
    gone: bool,
    /// Wo das Panel-Fenster zuletzt von hier gelegt wurde (nach `Gone` unbekannt).
    placed_at: Option<Area>,
    complained: bool,
}

impl Stage {
    fn new(panel: Hwnd) -> Stage {
        Stage {
            panel,
            window: None,
            look: None,
            image: Vec::new(),
            spans: Vec::new(),
            drawn: None,
            slide: Slide::closed(),
            painted: None,
            gone: false,
            placed_at: None,
            complained: false,
        }
    }

    fn take(&mut self, cmd: Cmd, now: f64) {
        match cmd {
            Cmd::Place(look) => self.look = Some(look),
            Cmd::Open { animate } => self.aim(0.0, animate, now),
            Cmd::Close { animate } => self.aim(1.0, animate, now),
        }
    }

    fn aim(&mut self, to: f64, animate: bool, now: f64) {
        let travels = self.look.is_some_and(|l| travel(&l.skin) != (0, 0));
        self.slide.aim(to, animate && travels, now);
    }

    fn paint(&mut self) -> Option<Paint> {
        let look = self.look?;
        // Erst hier: beim Zoomen stehen mehrere Größen an, gezeigt wird nur die letzte.
        if self.drawn != Some(look.skin) {
            self.image = render(&look.skin);
            self.spans = interior(&look.skin);
            self.drawn = Some(look.skin);
        }
        if self.slide.closed >= 1.0 {
            self.painted = None;
            return (!std::mem::replace(&mut self.gone, true)).then_some(Paint::Gone);
        }
        self.gone = false;
        let offset = self.slide.offset(travel(&look.skin));
        let now = Painted { look, offset };
        let before = self.painted.replace(now);
        let same_shape = before.is_some_and(|b| b.look.skin == look.skin && b.look.motion == look.motion);
        match look.motion {
            _ if before == Some(now) => None,
            Motion::Move if same_shape => Some(Paint::Glide { rect: look.rect, offset }),
            Motion::Move => Some(Paint::Enter { rect: look.rect, offset }),
            Motion::Wipe if same_shape && before.is_some_and(|b| b.offset == offset) => Some(Paint::Glide { rect: look.rect, offset: (0, 0) }),
            Motion::Wipe => Some(Paint::Wipe { rect: look.rect, shift: offset }),
        }
    }

    fn show(&mut self, paint: &Paint) {
        let done = match *paint {
            Paint::Gone => {
                if let Some(w) = &mut self.window {
                    w.hide();
                }
                self.placed_at = None;
                deck_win::region::set_rows(self.panel, &[])
            }
            Paint::Glide { rect, offset } => self.glide(rect.left + offset.0, rect.top + offset.1),
            Paint::Enter { rect, offset } => {
                let at = Area::new(rect.left + offset.0, rect.top + offset.1, rect.right + offset.0, rect.bottom + offset.1);
                let rows: Vec<(i32, i32, i32)> = self.spans.iter().map(|s| (s.y, s.x0, s.x1)).collect();
                let cut = deck_win::region::set_rows(self.panel, &rows);
                self.place_panel(at);
                let shown = self.shadow(at, rect, None);
                cut.and(shown)
            }
            Paint::Wipe { rect, shift } => {
                let size = (rect.width(), rect.height());
                let rows: Vec<(i32, i32, i32)> = shifted_spans(&self.spans, size, shift).iter().map(|s| (s.y, s.x0, s.x1)).collect();
                let cut = deck_win::region::set_rows(self.panel, &rows);
                self.place_panel(rect);
                let image = if shift == (0, 0) { None } else { Some(shifted_image(&self.image, size, shift)) };
                let shown = self.shadow(rect, rect, image);
                cut.and(shown)
            }
        };
        if let Err(e) = done
            && !std::mem::replace(&mut self.complained, true)
        {
            note(format!("Panel-Form: {e}"));
        }
    }

    /// Das Panel-Fenster auf `at` (Lage und Größe), wenn es nicht schon dort liegt.
    fn place_panel(&mut self, at: Area) {
        match self.placed_at {
            Some(prev) if prev == at => return,
            // Ein Panel, das schon steht, bleibt in der Z-Ordnung, wo es ist: sonst stiege es
            // über den Vorhang, und neben dem Standbild des alten Panels stünde das neue.
            Some(_) => native::move_in_place(self.panel.raw(), at),
            None => native::move_to(self.panel.raw(), at),
        }
        self.placed_at = Some(at);
    }

    fn shadow(&mut self, at: Area, rest: Area, image: Option<Vec<u8>>) -> deck_win::Result<()> {
        let area = |r: Area| Rect::new(r.left, r.top, r.right, r.bottom);
        if self.window.is_none() {
            self.window = ShadowWindow::new().ok();
        }
        match &mut self.window {
            Some(w) => w.show_resting(area(at), area(rest), image.as_deref().unwrap_or(&self.image), self.panel),
            None => Ok(()),
        }
    }

    /// Panel und Bild gemeinsam, gleich groß, an (`x`, `y`).
    fn glide(&mut self, x: i32, y: i32) -> deck_win::Result<()> {
        let Some(w) = &self.window else { return Ok(()) };
        let (Some(prev), shadow) = (self.placed_at, w.hwnd()) else { return Ok(()) };
        self.placed_at = Some(Area::new(x, y, x + prev.width(), y + prev.height()));
        move_together(&[Glide { hwnd: self.panel, above: None, x, y }, Glide { hwnd: shadow, above: Some(self.panel), x, y }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_core::dock::Edge;

    fn look(left: i32, motion: Motion) -> Look {
        Look { rect: Area::new(left, 0, left + 400, 224), skin: Skin { size: (400, 224), edge: Edge::Top, k: 1.0, light: true }, motion }
    }

    #[test]
    fn a_docked_panel_starts_hidden_and_enters_once_then_only_glides() {
        let mut s = Stage::new(Hwnd(0));
        s.take(Cmd::Place(look(100, Motion::Move)), 0.0);
        assert_eq!(s.paint(), Some(Paint::Gone));
        assert_eq!(s.paint(), None, "nichts Neues, nichts zu tun");
        s.take(Cmd::Open { animate: true }, 0.0);
        s.slide.step(10.0);
        let Some(Paint::Enter { offset, .. }) = s.paint() else { panic!("erst einmal ganz legen") };
        assert!(offset.1 < 0 && offset.1 > -224, "auf dem Weg: {offset:?}");
        s.slide.step(60.0);
        assert!(matches!(s.paint(), Some(Paint::Glide { .. })), "danach nur noch schieben");
        s.slide.step(400.0);
        assert_eq!(s.paint(), Some(Paint::Glide { rect: look(100, Motion::Move).rect, offset: (0, 0) }));
        assert!(!s.slide.moving());
    }

    #[test]
    fn a_new_size_while_open_lays_window_cut_and_image_anew() {
        let mut s = Stage::new(Hwnd(0));
        s.take(Cmd::Place(look(100, Motion::Move)), 0.0);
        s.take(Cmd::Open { animate: false }, 0.0);
        assert!(matches!(s.paint(), Some(Paint::Enter { offset: (0, 0), .. })));
        let mut taller = look(100, Motion::Move);
        taller.rect.bottom += 100;
        taller.skin.size.1 += 100;
        s.take(Cmd::Place(taller), 0.0);
        assert_eq!(s.paint(), Some(Paint::Enter { rect: taller.rect, offset: (0, 0) }));
    }

    #[test]
    fn wiping_moves_the_shape_and_moving_the_open_panel_only_moves_it() {
        let mut s = Stage::new(Hwnd(0));
        s.take(Cmd::Place(look(100, Motion::Wipe)), 0.0);
        s.take(Cmd::Open { animate: true }, 0.0);
        s.slide.step(60.0);
        let Some(Paint::Wipe { shift, .. }) = s.paint() else { panic!("die Form wandert") };
        assert!(shift.1 < 0);
        s.slide.step(400.0);
        assert!(matches!(s.paint(), Some(Paint::Wipe { shift: (0, 0), .. })));
        s.take(Cmd::Place(look(300, Motion::Wipe)), 400.0);
        assert_eq!(s.paint(), Some(Paint::Glide { rect: look(300, Motion::Wipe).rect, offset: (0, 0) }));
        let mut dark = look(300, Motion::Wipe);
        dark.skin.light = false;
        s.take(Cmd::Place(dark), 400.0);
        assert!(matches!(s.paint(), Some(Paint::Wipe { .. })));
    }

    #[test]
    fn a_floating_panel_appears_at_once() {
        let mut s = Stage::new(Hwnd(0));
        let mut free = look(100, Motion::Wipe);
        free.skin.edge = Edge::Off;
        s.take(Cmd::Place(free), 0.0);
        s.take(Cmd::Open { animate: true }, 0.0);
        assert!(!s.slide.moving());
        assert_eq!(s.paint(), Some(Paint::Wipe { rect: free.rect, shift: (0, 0) }));
    }

    #[test]
    fn closing_ends_hidden_and_reopening_enters_again() {
        let mut s = Stage::new(Hwnd(0));
        s.take(Cmd::Place(look(100, Motion::Move)), 0.0);
        s.take(Cmd::Open { animate: false }, 0.0);
        s.paint();
        s.take(Cmd::Close { animate: true }, 0.0);
        s.slide.step(1000.0);
        assert_eq!(s.paint(), Some(Paint::Gone));
        s.take(Cmd::Open { animate: true }, 1000.0);
        s.slide.step(1010.0);
        assert!(matches!(s.paint(), Some(Paint::Enter { .. })), "nach dem Verbergen ist die Lage unbekannt");
    }
}
