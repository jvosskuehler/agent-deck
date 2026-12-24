//! Fenster unter dem Vorhang umlegen, während Ringe, Schatten und Schein warten.

use super::*;

/// Legen unter dem Vorhang: höchstens so viele Züge, je mit [`OPEN_PAINT`] Zeit zum
/// Nachziehen und Zeichnen; Schluss, sobald nach einem Zug alle Fenster auf ihrer Kachel
/// liegen ([`place_until_still`]). Früher immer drei bzw. zwei Züge, also bis zu 360 ms
/// Standbild ohne Grund.
pub(super) const OPEN_ROUNDS: usize = 3;

pub(super) const OPEN_PAINT: Duration = Duration::from_millis(120);

/// Unter dem Vorhang ([`Desktop::curtain`]) über dem Monitor von `around` arbeiten:
/// `work` legt die Fenster, danach folgen Ringe, Schatten und Schein, dann geht der Vorhang
/// weg. Ohne Vorhang (geht nicht, Attrappe) bekommt `work` `None` statt der Wartefunktion
/// und macht es so schlicht wie möglich.
pub(super) fn under_curtain(d: &dyn Desktop, around: Option<Rect>, hold: &FrameHold, work: impl FnOnce(Option<&dyn Fn(Duration)>)) {
    let curtain = around.and_then(|r| wt_tiles::monitor_of(d, r)).and_then(|m| d.curtain(&[m]));
    let Some(curtain) = curtain else {
        work(None);
        return;
    };
    let holding = Holding::start(hold);
    work(Some(&|t| curtain.wait(t)));
    // Ringe, Schatten und Schein folgen den Fenstern, sobald der Halt weg ist; gelüftet wird,
    // wenn sie nachgezogen haben (zwei Durchgänge, höchstens 400 ms), nicht nach fester Zeit.
    crate::border_layers::catch_up(hold, &|t| curtain.wait(t));
    drop(holding);
    curtain.lift();
}

/// Wie [`under_curtain`], aber in Runden: meldet `more` nach einer Runde neue Arbeit (etwa
/// ein Klick während Legen und Nachziehen), läuft unter demselben Vorhang noch eine Runde.
/// Sonst ginge er für einen Augenblick weg, und man sähe die halbe Lage. `more` bekommt die
/// Wartefunktion des Vorhangs, falls es kurz auf einen Klick warten will.
pub(super) fn under_curtain_rounds(
    d: &dyn Desktop,
    around: Option<Rect>,
    hold: &FrameHold,
    mut round: impl FnMut(Option<&dyn Fn(Duration)>),
    more: impl Fn(&dyn Fn(Duration)) -> bool,
) {
    let curtain = around.and_then(|r| wt_tiles::monitor_of(d, r)).and_then(|m| d.curtain(&[m]));
    let Some(curtain) = curtain else {
        round(None);
        return;
    };
    let wait = |t| curtain.wait(t);
    loop {
        let holding = Holding::start(hold);
        round(Some(&wait));
        crate::border_layers::catch_up(hold, &wait);
        drop(holding);
        if !more(&wait) {
            break;
        }
    }
    curtain.lift();
}

/// Den Block in der Reihenfolge `slots` kacheln; muss dabei ein Fenster sichtbar umziehen,
/// unter dem Vorhang (zweimal gelegt: ein Terminal setzt seine Größe gern noch einmal).
pub(super) fn retile_veiled(d: &dyn Desktop, slots: &[String], hold: &FrameHold) {
    let plan = wt_tiles::tile_plan(d, slots, 0);
    if !wt_tiles::needs_moving(d, &plan) {
        wt_tiles::tile(d, slots, 0);
        return;
    }
    let around = plan.first().and_then(|(h, _)| d.window_rect(*h));
    under_curtain(d, around, hold, |wait| match wait {
        Some(wait) => place_until_still(d, slots, wait, 2),
        None => {
            wt_tiles::tile(d, slots, 0);
        }
    });
}

/// Unter dem Vorhang kacheln, bis nach einem Zug (und [`OPEN_PAINT`] zum Zeichnen) jedes
/// Fenster auf seiner Kachel liegt, höchstens `rounds` Züge. Ein Terminal setzt seine
/// Größe gern noch einmal selbst (ganze Zeichen, Rand weg): dann gibt es den nächsten Zug.
pub(super) fn place_until_still(d: &dyn Desktop, slots: &[String], wait: &dyn Fn(Duration), rounds: usize) {
    for _ in 0..rounds {
        wt_tiles::tile(d, slots, 0);
        wait(OPEN_PAINT);
        if !wt_tiles::needs_moving(d, &wt_tiles::tile_plan(d, slots, 0)) {
            return;
        }
    }
}

/// Hält [`FrameHold`] bis zum Ende des Auftrags, auch wenn der abstürzt.
pub(super) struct Holding(FrameHold);

impl Holding {
    pub(super) fn start(hold: &FrameHold) -> Holding {
        hold.store(true, Ordering::SeqCst);
        Holding(hold.clone())
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
        // Ränder und Schein ziehen sofort nach, nicht erst im nächsten Takt.
        crate::status_glow::wake();
    }
}
