//! Höchsthöhe eines nativen Menüs: darüber zeigt Windows oben und unten Pfeile und
//! rollt. Ohne Grenze reichte eine lange Liste über den ganzen Monitor.

use windows::Win32::UI::WindowsAndMessaging::{HMENU, MENUINFO, MIM_MAXHEIGHT, SetMenuInfo};

use crate::types::{Error, Result};

/// So viel vom Arbeitsbereich des Monitors darf ein langes Menü höchstens einnehmen.
const SHARE: f64 = 0.5;

/// Die Höchsthöhe (Pixel) auf einem Monitor mit so hohem Arbeitsbereich.
pub fn max_height(work_height: i32) -> u32 {
    (f64::from(work_height.max(0)) * SHARE).round() as u32
}

/// `menu` = Griff des Menüs oder Untermenüs (`hpopupmenu`).
pub fn limit(menu: isize, height: u32) -> Result<()> {
    let info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_MAXHEIGHT, cyMax: height, ..Default::default() };
    // SAFETY: Der Griff gehört einem lebenden Menü des Aufrufers; `info` lebt über den Aufruf.
    unsafe { SetMenuInfo(HMENU(menu as *mut _), &info) }.map_err(|e| Error::win("SetMenuInfo", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_menu_takes_at_most_half_of_the_work_area() {
        assert_eq!(max_height(1400), 700);
        assert_eq!(max_height(-5), 0, "0 heißt für Windows: keine eigene Grenze");
    }

    #[test]
    fn windows_keeps_the_limit_on_a_real_menu() {
        use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, GetMenuInfo};
        // SAFETY: ein eigenes, nie gezeigtes Menü, das der Test wieder abräumt.
        unsafe {
            let m = CreatePopupMenu().unwrap();
            limit(m.0 as isize, 321).unwrap();
            let mut got = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_MAXHEIGHT, ..Default::default() };
            GetMenuInfo(m, &mut got).unwrap();
            DestroyMenu(m).unwrap();
            assert_eq!(got.cyMax, 321);
        }
    }
}
