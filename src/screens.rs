//! Мониторы: список для страницы и поиск места, куда перенести рабочий стол.
use serde::Serialize;
use tauri::{AppHandle, Manager};
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Screen {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// На нём главное окно программы.
    pub here: bool,
    #[serde(skip)]
    pub work: RECT,
}

impl Screen {
    pub fn rect(&self) -> RECT {
        RECT { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

unsafe fn info(m: HMONITOR) -> Option<(String, MONITORINFO)> {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    GetMonitorInfoW(m, (&raw mut i).cast()).as_bool().then(|| {
        (String::from_utf16_lossy(i.szDevice.split(|c| *c == 0).next().unwrap_or_default()), i.monitorInfo)
    })
}

/// Все мониторы слева направо. `main`: главное окно.
pub fn all(main: HWND) -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HMONITOR>)).push(m);
        true.into()
    }
    let mut found: Vec<HMONITOR> = vec![];
    let here = name_of(main);
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut found as isize)) };
    let mut list: Vec<Screen> = found
        .into_iter()
        .filter_map(|m| unsafe { info(m) })
        .map(|(name, i)| {
            let r = i.rcMonitor;
            Screen { here: name == here, name, x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, work: i.rcWork }
        })
        .collect();
    list.sort_by_key(|s| (s.x, s.y));
    list
}

/// Имя монитора, на котором окно.
pub fn name_of(window: HWND) -> String {
    unsafe { info(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)) }.map(|i| i.0).unwrap_or_default()
}

/// Рабочая область монитора, на котором мышь.
pub fn under_cursor() -> RECT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
        info(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)).map(|i| i.1.rcWork).unwrap_or_default()
    }
}

/// Соседний монитор по кругу.
pub fn next(list: &[Screen], from: &str, step: i32) -> Option<Screen> {
    let at = list.iter().position(|s| s.name == from)? as i32;
    list.get((at + step).rem_euclid(list.len() as i32) as usize).filter(|s| s.name != from).cloned()
}

/// Окно размером `size` внутри рабочей области. `at`: желаемый угол, иначе посередине.
pub fn fit(work: RECT, size: (i32, i32), at: Option<(i32, i32)>) -> RECT {
    let (w, h) = (size.0.min(work.right - work.left), size.1.min(work.bottom - work.top));
    let (x, y) = at.unwrap_or(((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2));
    let (x, y) = (x.clamp(work.left, work.right - w), y.clamp(work.top, work.bottom - h));
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

fn main_window(app: &AppHandle) -> HWND {
    app.get_webview_window("main").and_then(|w| w.hwnd().ok()).unwrap_or_default()
}

#[tauri::command]
pub fn screens(app: AppHandle) -> Vec<Screen> {
    all(main_window(&app))
}

/// Подключение отпустили за пределами окна: на каком мониторе. None, если курсор ещё над окном.
#[tauri::command]
pub fn dropped(app: AppHandle) -> Option<String> {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    unsafe {
        GetCursorPos(&mut p).ok()?;
        GetWindowRect(main_window(&app), &mut r).ok()?;
        if PtInRect(&r, p).as_bool() {
            return None;
        }
        info(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)).map(|i| i.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, x: i32) -> Screen {
        Screen { name: name.into(), x, y: 0, w: 1920, h: 1080, here: false, work: RECT::default() }
    }

    #[test]
    fn neighbours_go_round() {
        let list = [at("a", -1920), at("b", 0), at("c", 1920)];
        let to = |from, step| next(&list, from, step).map(|s| s.name);
        assert_eq!((to("a", 1).as_deref(), to("c", 1).as_deref(), to("a", -1).as_deref()), (Some("b"), Some("a"), Some("c")));
        assert_eq!(to("пропал", 1), None);
        assert_eq!(next(&list[..1], "a", 1), None);
    }

    #[test]
    fn window_stays_inside() {
        let work = RECT { left: -1920, top: 0, right: 0, bottom: 1032 };
        assert_eq!(fit(work, (1200, 780), None), RECT { left: -1560, top: 126, right: -360, bottom: 906 });
        assert_eq!(fit(work, (1200, 780), Some((-100, 900))), RECT { left: -1200, top: 252, right: 0, bottom: 1032 });
        assert_eq!(fit(work, (3000, 2000), None), work);
    }
}
