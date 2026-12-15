//! Handprobe für die Vorschaubilder (`deck_win::thumbs`), gedacht für die Test-VM.
//!
//! Aufruf: `thumb-demo <Teil des Fenstertitels> [Sekunden=10]`. Nimmt das erste sichtbare
//! Fenster, dessen Titel den Text enthält, und hängt sein Bild in halber Größe mit blauem
//! Ring an den Mauszeiger (Zeiger oben in der Mitte). Nach der halben Zeit gleitet das
//! Bild in 180 ms auf 30 % verkleinert in die obere linke Ecke des Hauptmonitors, am Ende
//! verschwindet es.
//!
//! Ein Konsolenprogramm, damit man die Ausgabe sieht; ausgeliefert wird es nicht.

use std::process::ExitCode;
use std::time::Duration;

use deck_win::thumbs::{ThumbId, Thumbs};
use deck_win::{Hwnd, Rect, arrange, dpi, monitor, window};

const RING_RGB: u32 = 0x3B82F6;
const RING_PX: i32 = 3;

fn scaled(size: (i32, i32), factor: f64) -> (i32, i32) {
    let side = |v: i32| ((f64::from(v) * factor).round() as i32).max(1);
    (side(size.0), side(size.1))
}

fn find(needle: &str) -> Option<(Hwnd, Rect)> {
    let needle = needle.to_lowercase();
    window::visible_top_level()
        .into_iter()
        .filter(|&h| window::title_of(h).to_lowercase().contains(&needle))
        .find_map(|h| {
            let rect = arrange::visible_rect(h).or_else(|| arrange::window_rect(h))?;
            (!rect.is_empty()).then_some((h, rect))
        })
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let needle = args.next().ok_or("Aufruf: thumb-demo <Teil des Fenstertitels> [Sekunden=10]")?;
    let seconds: f64 = match args.next() {
        Some(s) => s.parse().map_err(|e| format!("Sekunden unlesbar: {e}"))?,
        None => 10.0,
    };
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err("Sekunden müssen größer als 0 sein".into());
    }
    // Ohne das rechnet Windows Koordinaten auf skalierten Monitoren um, und Bild und
    // Zeiger lägen auseinander.
    dpi::enable_per_monitor_v2();
    let (src, rect) = find(&needle).ok_or_else(|| format!("kein sichtbares Fenster mit {needle:?} im Titel"))?;
    println!("Fenster {:#x} „{}“ bei {rect:?}", src.raw(), window::title_of(src));

    let full = (rect.width(), rect.height());
    let half = scaled(full, 0.5);
    let thumbs = Thumbs::start();
    // Start über dem Fenster selbst; von dort holt `follow` das Bild weich an den Zeiger.
    thumbs.show(ThumbId::Drag, src, Rect::from_xywh(rect.left, rect.top, half.0, half.1), RING_RGB, RING_PX);
    thumbs.follow(ThumbId::Drag, half, (-half.0 / 2, 0));
    println!("folgt dem Zeiger, Größe {half:?}");
    std::thread::sleep(Duration::from_secs_f64(seconds / 2.0));
    println!("Lage vor dem Gleiten: {:?}", thumbs.rect(ThumbId::Drag));

    let corner = monitor::monitors().into_iter().find(|m| m.primary).map(|m| m.rect).unwrap_or_default();
    let small = scaled(full, 0.3);
    thumbs.glide(ThumbId::Drag, Rect::from_xywh(corner.left, corner.top, small.0, small.1), 180);
    println!("gleitet in die Ecke, Größe {small:?}");
    std::thread::sleep(Duration::from_secs_f64(seconds / 2.0));
    println!("Lage am Ende: {:?}", thumbs.rect(ThumbId::Drag));

    thumbs.hide(ThumbId::Drag);
    // Dem Thread Zeit für das Verstecken lassen, bevor der Prozess endet.
    std::thread::sleep(Duration::from_millis(200));
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
