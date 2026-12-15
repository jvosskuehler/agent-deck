//! Wo die Kontenliste der Leiste liegt. Sie ist ein eigenes Fenster, weil das Panel genau
//! so groß ist wie sein Inhalt: unter der Leiste wäre im Panel kein Platz, darüber
//! verdeckte sie die Kacheln.
//!
//! Regel: linke Kante an der des Kontoknopfs, direkt unter der Unterkante des Panels.
//! Reicht der Monitor darunter nicht (unten angedockt, tief schwebend), steht sie über
//! der Leiste, also über dem Panel. Die Einzelheiten eines Kontos stehen rechts neben der
//! Liste, ohne Platz dort links. Nichts davon verlässt die Arbeitsfläche des Monitors.
//!
//! Das Fenster ist eine feste Bühne: Liste, daneben Platz für die größten Einzelheiten,
//! rundum Luft für den Schatten. Sie ändert ihre Größe beim Zeigen auf eine Zeile nicht,
//! sonst zuckte die Liste (Fensterlage und Bild kommen nicht im selben Bild an).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dock::Area;
use crate::tooltip::ScreenRect;

/// Luft für den Schatten links und rechts, oben und unten (CSS-Pixel). Dieselben Werte
/// stehen in `app/src/logic/accountList.ts`; der Schatten fällt nach unten.
pub const PAD_X: f64 = 18.0;
pub const PAD_TOP: f64 = 8.0;
pub const PAD_BOTTOM: f64 = 30.0;
/// Abstand zwischen Liste und Einzelheiten.
pub const TIP_GAP: f64 = 6.0;
/// Abstand zwischen Panel bzw. Leiste und Liste.
pub const LIST_GAP: f64 = 6.0;
/// Abstand der sichtbaren Flächen zum Rand der Arbeitsfläche.
pub const EDGE_MARGIN: f64 = 6.0;

/// Woran die Liste hängt, in physischen Bildschirmpixeln (von der Oberfläche).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Anchors {
    /// Der Kontoknopf: seine linke Kante ist die der Liste.
    pub button: ScreenRect,
    /// Die untere Leiste: über ihr steht die Liste, wenn darunter kein Platz ist.
    pub bar: ScreenRect,
    /// Das sichtbare Panel: unter seiner Unterkante steht die Liste.
    pub panel: ScreenRect,
}

/// Gemessene Größen in CSS-Pixeln: die Liste und die größten Einzelheiten (0 = keine).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sizes {
    pub list_width: f64,
    pub list_height: f64,
    pub tip_width: f64,
    pub tip_height: f64,
}

/// Wie die Oberfläche die Bühne füllt (Antwort auf `account_list_size`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AccountListLayout {
    /// Die Liste steht über der Leiste: sie liegt am unteren Rand der Bühne.
    pub above: bool,
    /// Die Einzelheiten stehen links von der Liste.
    pub tip_left: bool,
}

/// Lage des Fensters und der Liste darin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Das Fenster (die ganze Bühne samt Luft für den Schatten).
    pub window: Area,
    /// Die sichtbare Liste.
    pub card: Area,
    pub layout: AccountListLayout,
}

/// Lage der Kontenliste auf der Arbeitsfläche `work`. `factor` rechnet CSS-Pixel in
/// Bildschirmpixel um: Skalierung des Monitors mal Zoom des Panels.
pub fn place(anchors: Anchors, sizes: Sizes, work: Area, factor: f64) -> Placed {
    let px = |css: f64| (css * factor).round() as i32;
    let (list_w, list_h) = (px(sizes.list_width), px(sizes.list_height));
    let has_tip = sizes.tip_width > 0.0 && sizes.tip_height > 0.0;
    let (tip_w, tip_h) = if has_tip { (px(sizes.tip_width), px(sizes.tip_height)) } else { (0, 0) };
    let side = if has_tip { px(TIP_GAP) + tip_w } else { 0 };
    let (lo, hi) = (work.left + px(EDGE_MARGIN), work.right - px(EDGE_MARGIN));

    let mut left = anchors.button.x.clamp(lo, (hi - list_w).max(lo));
    let fits_right = left + list_w + side <= hi;
    let tip_left = has_tip && !fits_right && left - side >= lo;
    if has_tip && !fits_right && !tip_left {
        // Auf keiner Seite Platz: die Liste rückt nach links, bis beides nebeneinander passt.
        left = (hi - side - list_w).max(lo);
    }

    let height = list_h.max(tip_h);
    let below = anchors.panel.y + anchors.panel.height + px(LIST_GAP);
    let above = below + height > work.bottom - px(EDGE_MARGIN);
    let top = if above { (anchors.bar.y - px(LIST_GAP) - height).max(work.top + px(EDGE_MARGIN)) } else { below };

    let win_left = left - px(PAD_X) - if tip_left { side } else { 0 };
    let win_top = top - px(PAD_TOP);
    let window = Area::new(win_left, win_top, win_left + px(PAD_X) * 2 + list_w + side, win_top + px(PAD_TOP) + height + px(PAD_BOTTOM));
    let card_top = if above { top + height - list_h } else { top };
    Placed {
        window,
        card: Area::new(left, card_top, left + list_w, card_top + list_h),
        layout: AccountListLayout { above, tip_left },
    }
}

#[cfg(test)]
#[path = "account_list_tests.rs"]
mod tests;
