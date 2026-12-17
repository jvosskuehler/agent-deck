//! Das Aussehen der Agentenfenster: eckige Ecken und ein Rand in der Farbe der
//! Linie zwischen den Kacheln (`deck_core::group_shadow::line_rgb`): die runde Win11-Ecke
//! und der halbdurchsichtige Win11-Rand ließen dort den Hintergrund durchscheinen. Dazu
//! kommt jedes Agentenfenster einmal in die eigene Taskleisten-Gruppe der Agenten
//! (`deck_win::taskbar`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use deck_core::group_shadow::line_rgb;
use deck_core::wt::WINDOW_CLASS;
use deck_win::Hwnd;
use deck_win::effects::Desktop;
use deck_win::focus::Corners;
use deck_win::taskbar::TaskbarGroup;

use crate::applog::note;
use crate::wt_host::{HostMap, WtHost};

/// So oft wird nach neuen Agentenfenstern geschaut; ein Blick kostet ein EnumWindows.
const EVERY: Duration = Duration::from_millis(250);

/// Welche Agentenfenster schon gestylt sind, und mit welcher Randfarbe.
pub struct AgentWindows {
    desktop: Arc<dyn Desktop>,
    hosts: HostMap,
    /// Taskleisten-Gruppe der Agenten; `None` = Fenster bleiben beim Terminal-Knopf.
    group: Option<TaskbarGroup>,
    styled: HashMap<Hwnd, u32>,
}

impl AgentWindows {
    pub fn new(desktop: Arc<dyn Desktop>, hosts: HostMap, group: Option<TaskbarGroup>) -> AgentWindows {
        AgentWindows { desktop, hosts, group, styled: HashMap::new() }
    }

    /// Einmal hinschauen: neue Agentenfenster stylen, nach einem Wechsel von hell und
    /// dunkel alle neu färben. Windows vergibt Handles neu: zugegangene werden vergessen.
    pub fn step(&mut self) {
        let line = line_rgb(self.desktop.light_theme() != Some(false));
        let windows = self.desktop.class_windows(WINDOW_CLASS);
        self.styled.retain(|h, _| windows.iter().any(|w| w.hwnd == *h));
        for w in windows {
            if WtHost::slot_of_title(&self.hosts, &w.title).is_none() {
                continue;
            }
            let seen = self.styled.get(&w.hwnd).copied();
            if seen == Some(line) {
                continue;
            }
            if seen.is_none() {
                let _ = self.desktop.set_corners(w.hwnd, Corners::Square);
                if let Some(group) = &self.group
                    && let Err(e) = self.desktop.join_taskbar_group(w.hwnd, group)
                {
                    note(format!("Taskleisten-Gruppe für {}: {e}", w.title));
                }
            }
            if self.desktop.set_border(w.hwnd, line).is_ok() {
                self.styled.insert(w.hwnd, line);
            }
        }
    }
}

pub fn start(desktop: Arc<dyn Desktop>, hosts: HostMap, group: Option<TaskbarGroup>) {
    std::thread::Builder::new()
        .name("agent-windows".into())
        .spawn(move || {
            let mut watch = AgentWindows::new(desktop, hosts, group);
            loop {
                watch.step();
                std::thread::sleep(EVERY);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeDesktop;
    use deck_win::Rect;
    use std::collections::BTreeMap;
    use std::sync::RwLock;

    fn hosts() -> HostMap {
        Arc::new(RwLock::new(BTreeMap::from([("A".to_string(), "C:/r".to_string())])))
    }

    fn group() -> Option<TaskbarGroup> {
        Some(TaskbarGroup { app_id: "Agents".into(), icon: "a.ico".into(), name: "Agent Deck".into() })
    }

    #[test]
    fn agent_windows_get_square_corners_and_a_border_once_and_foreign_windows_never() {
        let d = Arc::new(FakeDesktop::default());
        d.add_wt(Hwnd(5), "A1", Rect::new(0, 0, 10, 10), false);
        d.add_wt(Hwnd(6), "PowerShell", Rect::new(0, 0, 10, 10), false);
        let mut w = AgentWindows::new(d.clone(), hosts(), group());
        w.step();
        w.step();
        assert_eq!(d.cornered(), vec![Hwnd(5)]);
        assert_eq!(d.bordered(), vec![(Hwnd(5), 0xCECACD)], "Linienfarbe, ohne Auskunft hell");
        assert_eq!(d.grouped(), vec![(Hwnd(5), "Agents".to_string())]);
    }

    #[test]
    fn a_theme_change_recolors_the_border_but_does_not_regroup() {
        let d = Arc::new(FakeDesktop::default());
        d.add_wt(Hwnd(5), "A1", Rect::new(0, 0, 10, 10), false);
        let mut w = AgentWindows::new(d.clone(), hosts(), group());
        w.step();
        d.set_light(Some(false));
        w.step();
        assert_eq!(d.bordered(), vec![(Hwnd(5), 0xCECACD), (Hwnd(5), 0x4A4744)]);
        assert_eq!(d.grouped().len(), 1);
    }

    #[test]
    fn a_reused_handle_of_a_new_agent_window_is_styled_again() {
        let d = Arc::new(FakeDesktop::default());
        d.add_wt(Hwnd(5), "A1", Rect::new(0, 0, 10, 10), false);
        let mut w = AgentWindows::new(d.clone(), hosts(), group());
        w.step();
        d.remove_wt(Hwnd(5));
        w.step();
        d.add_wt(Hwnd(5), "A2", Rect::new(0, 0, 10, 10), false);
        w.step();
        assert_eq!(d.grouped().len(), 2);
        assert_eq!(d.cornered(), vec![Hwnd(5), Hwnd(5)]);
    }

    #[test]
    fn without_a_group_the_windows_stay_with_the_terminal() {
        let d = Arc::new(FakeDesktop::default());
        d.add_wt(Hwnd(5), "A1", Rect::new(0, 0, 10, 10), false);
        let mut w = AgentWindows::new(d.clone(), hosts(), None);
        w.step();
        assert!(d.grouped().is_empty());
    }
}
