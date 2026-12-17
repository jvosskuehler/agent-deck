//! Vorschau eines geparkten Chats neben seiner Karte.
//!
//! Ein verstecktes Fenster zeichnet nicht, ein Live-Abbild (`deck_win::thumbs`) gibt es nur
//! von einem sichtbaren. Darum wird das Fenster für die Dauer der Vorschau außerhalb aller
//! Monitore gezeigt (ohne es zu aktivieren) und danach wieder versteckt. Der Host kachelt es
//! nicht, weil der Slot geparkt ist.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use deck_core::group_shadow::{ring_px, ring_rgb};
use deck_core::standby;
use deck_core::wt::WINDOW_CLASS;
use deck_win::effects::Desktop;
use deck_win::thumbs::ThumbId;
use deck_win::{Hwnd, Rect};

use crate::standby::{StandbyCtl, rect};

/// So lange bekommt das Terminal Zeit, nach dem Zeigen einmal zu zeichnen.
pub(crate) const PAINT: Duration = Duration::from_millis(70);

/// Eine Lage außerhalb aller Monitore, gleiche Größe: dort stört das Fenster niemanden.
pub fn offscreen(d: &dyn Desktop, size: (i32, i32)) -> Rect {
    let mons = d.monitors();
    let right = mons.iter().map(|m| m.rect.right).max().unwrap_or(1920);
    let top = mons.iter().map(|m| m.rect.top).min().unwrap_or(0);
    Rect::from_xywh(right + 400, top, size.0, size.1)
}

/// Fenster und sichtbare Größe des Fensters von `slot` (auch versteckt).
fn window_of(d: &dyn Desktop, slot: &str) -> Option<(Hwnd, (i32, i32))> {
    let h = d.find_window(WINDOW_CLASS, slot)?;
    // Sichtbarer Rahmen wie bei `place`: mit dem Außenrechteck wüchse das Fenster bei jeder
    // Vorschau um den Greifrand, und das Terminal bräche seinen Inhalt neu um.
    let r = d.frame_rect(h)?;
    Some((h, (r.width().max(200), r.height().max(150))))
}

/// Fenster eines geparkten Slots zeigen, wo es niemand sieht. Liefert Fenster und Größe.
pub fn reveal_offscreen(d: &dyn Desktop, slot: &str) -> Option<(Hwnd, (i32, i32))> {
    let (h, size) = window_of(d, slot)?;
    let _ = d.place(h, offscreen(d, size));
    let _ = d.set_visible(h, true);
    Some((h, size))
}

/// Vorschau an den Zeiger anpassen: zeigen, wechseln oder wegnehmen. Wo sie stehen wird,
/// trägt sie gleich in `hover.chat` ein: bis dorthin hält sie der Zeiger.
pub fn sync(c: &mut StandbyCtl, d: Arc<dyn Desktop>) {
    let want = c.hover.peek.clone().filter(|_| c.hover.show);
    if c.peek == want {
        return;
    }
    let old = c.peek.take();
    let thumbs = c.thumbs.clone();
    let target = want.as_ref().and_then(|slot| {
        let side = c.parked.side_of(slot)?;
        let list = c.parked.list(side);
        let idx = list.iter().position(|s| s == slot)?;
        let center = standby::mark_center(c.work, idx, list.len(), c.scale);
        let (_, size) = window_of(d.as_ref(), slot)?;
        Some((slot.clone(), standby::peek_rect(size, c.work, side, center, c.scale), c.scale, c.status_of(slot)))
    });
    c.hover.chat = target.as_ref().map(|t| t.1);
    let light = d.light_theme().unwrap_or(false);
    c.peek = want;
    c.worker.run(move || {
        if let Some(slot) = old {
            crate::peek_scroll::release();
            thumbs.hide(ThumbId::Peek);
            if let Some(h) = d.find_window(WINDOW_CLASS, &slot) {
                let _ = d.set_visible(h, false);
            }
        }
        let Some((slot, at, scale, status)) = target else { return };
        let Some((h, size)) = reveal_offscreen(d.as_ref(), &slot) else { return };
        std::thread::sleep(PAINT);
        thumbs.show(ThumbId::Peek, h, rect(at), ring_rgb(status, light), (ring_px(scale) * 2) as i32);
        crate::peek_scroll::aim(rect(at), h, offscreen(d.as_ref(), size));
    });
}

/// Die Vorschau von `slot` gehört ab jetzt dem Ziehen oder der Rückkehr: ihr Fenster bleibt
/// gezeigt, und ihr Bild steht, bis der Neue sein eigenes zeigt und es wegnimmt (sonst
/// fehlte es ein Bild lang).
pub fn hand_over(c: &mut StandbyCtl, slot: &str) -> Handover {
    let handed = c.peek.as_deref() == Some(slot);
    if handed {
        c.peek = None;
    }
    let (tx, done) = channel();
    c.worker.run(move || {
        if handed {
            crate::peek_scroll::release();
        }
        let _ = tx.send(());
    });
    Handover { handed, done }
}

pub struct Handover {
    /// Die Vorschau dieses Slots war offen: sein Fenster ist schon gezeigt.
    pub handed: bool,
    done: Receiver<()>,
}

impl Handover {
    /// Warten, bis die Vorschau erledigt hat, was sie schon angefangen hat (höchstens 1 s):
    /// sonst zeigte ein später Auftrag ihr Bild noch, nachdem der Neue es weggenommen hat.
    pub fn wait(&self) {
        let _ = self.done.recv_timeout(Duration::from_secs(1));
    }
}
