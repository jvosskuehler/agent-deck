//! Scrollen mit der mittleren Maustaste in den Agentenfenstern (`deck_core::autoscroll`):
//! ein eigener Thread hält den Maus-Haken (`deck_win::mouse_hook`), zeigt das Ankerzeichen
//! und schickt dem Fenster Rastschritte des Mausrads. Fremde Fenster und die Titelleiste
//! der Agenten bleiben unberührt. Derselbe Haken leitet das Mausrad über der Vorschau der
//! Ablage weiter (`peek_scroll.rs`), auch wenn das Scrollen mit der Mitteltaste aus ist.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use deck_core::autoscroll::{ANCHOR_PT, Session};
use deck_core::wt::WINDOW_CLASS;
use deck_win::effects::Desktop;
use deck_win::mouse_hook::{self, Button};
use deck_win::shadow_window::ShadowWindow;
use deck_win::{Hwnd, Rect};

use crate::applog::note;
use crate::wt_host::{HostMap, WtHost};

/// Takt, solange gescrollt wird.
const TICK: Duration = Duration::from_millis(16);
/// Höhe der Titelleiste eines Terminals in Punkten: dort schließt die mittlere Taste Tabs.
const TITLE_PT: f64 = 44.0;

struct Running {
    session: Session,
    hwnd: Hwnd,
}

struct State {
    desktop: Arc<dyn Desktop>,
    hosts: HostMap,
    t0: Instant,
    running: Option<Running>,
    anchor: Option<ShadowWindow>,
    failed: bool,
    /// Scrollen mit der mittleren Taste eingeschaltet.
    middle: bool,
}

impl State {
    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Das Agentenfenster unter dem Punkt, wenn er in seinem Terminal liegt.
    fn agent_at(&self, at: (i32, i32)) -> Option<Hwnd> {
        let hwnd = mouse_hook::window_at(at)?;
        if deck_win::window::class_of(hwnd) != WINDOW_CLASS {
            return None;
        }
        WtHost::slot_of_title(&self.hosts, &deck_win::window::title_of(hwnd))?;
        let top = self.desktop.window_rect(hwnd)?.top;
        (f64::from(at.1 - top) > TITLE_PT * self.desktop.scale_of(hwnd)).then_some(hwnd)
    }

    fn begin(&mut self, hwnd: Hwnd, at: (i32, i32)) {
        let scale = self.desktop.scale_of(hwnd);
        self.running = Some(Running { session: Session::start(at, scale, self.now()), hwnd });
        let size = (ANCHOR_PT * scale).round() as i32;
        let image = deck_core::autoscroll::anchor_image(i64::from(size), self.desktop.light_theme() != Some(false));
        if self.anchor.is_none() {
            self.anchor = ShadowWindow::new().ok();
        }
        let area = Rect::from_xywh(at.0 - size / 2, at.1 - size / 2, size, size);
        if let Some(w) = self.anchor.as_mut()
            && let Err(e) = w.show_on_top(area, &image)
        {
            self.fail(format!("Ankerzeichen: {e}"));
        }
    }

    fn end(&mut self) {
        self.running = None;
        if let Some(w) = self.anchor.as_mut() {
            w.hide();
        }
    }

    fn button(&mut self, button: Button, at: (i32, i32)) -> bool {
        if matches!(button, Button::OtherDown | Button::MiddleDown)
            && let Some(hwnd) = mouse_hook::window_at(at)
        {
            crate::status_glow::lift_before(hwnd);
        }
        if let Button::Wheel(delta) = button {
            return crate::peek_scroll::on_wheel(delta, at);
        }
        if !self.middle {
            return false;
        }
        let now = self.now();
        match (button, self.running.as_mut()) {
            (Button::MiddleDown, None) => match self.agent_at(at) {
                Some(hwnd) => {
                    self.begin(hwnd, at);
                    true
                }
                None => false,
            },
            (Button::MiddleUp, Some(r)) => {
                if r.session.release(at, now) {
                    self.end();
                }
                true
            }
            (Button::MiddleDown | Button::OtherDown, Some(_)) => {
                self.end();
                true
            }
            (Button::MiddleUp | Button::OtherDown, None) | (Button::Wheel(_), _) => false,
        }
    }

    fn tick(&mut self) -> Option<Duration> {
        let now = self.now();
        let r = self.running.as_mut()?;
        if !deck_win::window::is_window(r.hwnd) {
            self.end();
            return None;
        }
        let notches = mouse_hook::cursor().map_or(0, |c| r.session.tick(c, now));
        let (hwnd, at) = (r.hwnd, r.session.anchor);
        if notches != 0
            && let Err(e) = mouse_hook::wheel(hwnd, notches, at)
        {
            self.fail(format!("Scrollen mit der mittleren Taste: {e}"));
        }
        Some(TICK)
    }

    fn fail(&mut self, text: String) {
        if !std::mem::replace(&mut self.failed, true) {
            note(text);
        }
    }
}

/// Den Thread starten. Ohne Haken gibt es das Scrollen eben nicht (einmal ins Log).
pub fn start(desktop: Arc<dyn Desktop>, hosts: HostMap, middle: bool) {
    std::thread::Builder::new()
        .name("middle-scroll".into())
        .spawn(move || {
            let state = Rc::new(RefCell::new(State { desktop, hosts, t0: Instant::now(), running: None, anchor: None, failed: false, middle }));
            let on_button = state.clone();
            if middle {
                note("Scrollen mit der mittleren Maustaste aktiv");
            }
            let done = mouse_hook::run(
                move |button, at| on_button.try_borrow_mut().is_ok_and(|mut s| s.button(button, at)),
                || state.try_borrow_mut().ok().and_then(|mut s| s.tick()),
            );
            if let Err(e) = done {
                note(format!("Scrollen mit der mittleren Maustaste nicht verfügbar: {e}"));
            }
        })
        .ok();
}
