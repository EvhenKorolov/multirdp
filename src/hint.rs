//! Подсказка с логином и паролем рядом с окном «Безопасность Windows». Заполнить то окно
//! сама программа не может, Windows это запрещает, поэтому пароль вставляет пользователь.
//! Окно отдельное, чтобы стоять рядом с ним.
use crate::widget::float;
use serde::Serialize;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Serialize)]
pub struct Hint {
    pub id: String,
    pub name: String,
    pub host: String,
    pub user: String,
    /// Странице уходит только по кнопке «Показать».
    #[serde(skip)]
    pub password: String,
}

static HINTS: Mutex<Vec<Hint>> = Mutex::new(vec![]);
const UNICODE_TEXT: u32 = 13;

/// Пароль, который мы положили в буфер, и когда.
static COPIED: Mutex<Option<(Instant, String)>> = Mutex::new(None);

fn hints() -> MutexGuard<'static, Vec<Hint>> {
    HINTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// `owner`: окно, над которым Windows откроет своё.
pub fn show(app: &AppHandle, hint: Hint, owner: HWND) {
    let id = hint.id.clone();
    let mut list = hints();
    list.retain(|h| h.id != id);
    list.push(hint);
    drop(list);
    let (app, owner) = (app.clone(), owner.0 as isize);
    std::thread::spawn(move || follow(&app, &id, owner));
}

/// Держит подсказку рядом с окном Windows, пока вход не закончится: то появляется
/// с опозданием, меняет размер, а после неверного пароля открывается заново.
fn follow(app: &AppHandle, id: &str, owner: isize) {
    let (mut shown, mut at) = (0, RECT::default());
    while hints().iter().any(|h| h.id == id) {
        match unsafe { dialog_of(owner) } {
            Some(dialog) => {
                let Ok(window) = window(app) else { return };
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(dialog, &mut r) };
                if r != at {
                    at = r;
                    let (x, y) = unsafe { beside(dialog, r, &window) };
                    let _ = window.set_position(PhysicalPosition::new(x, y));
                }
                // Закрытую пользователем подсказку для того же окна не возвращаем.
                if shown != dialog.0 as isize {
                    shown = dialog.0 as isize;
                    let _ = window.emit("hints", ());
                    float(&window, true);
                }
            }
            None if shown != 0 => {
                shown = 0;
                hint_close(app.clone());
            }
            None => {}
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

pub fn hide(app: &AppHandle, id: &str) {
    let mut list = hints();
    let before = list.len();
    list.retain(|h| h.id != id);
    let (changed, empty) = (list.len() != before, list.is_empty());
    drop(list);
    if !changed {
        return;
    }
    forget_copied();
    if let Some(w) = app.get_webview_window("hint") {
        let _ = w.emit("hints", ());
        if empty {
            float(&w, false);
        }
    }
}

fn window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    match app.get_webview_window("hint") {
        Some(w) => Ok(w),
        None => WebviewWindowBuilder::new(app, "hint", WebviewUrl::App("hint.html".into()))
            .title("Логин и пароль")
            .inner_size(340.0, 230.0)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            // Не попадает на снимки экрана и в демонстрацию экрана.
            .content_protected(true)
            .visible(false)
            .build(),
    }
}

pub unsafe fn dialog_of(owner: isize) -> Option<HWND> {
    owned(owner, w!("Credential Dialog Xaml Host"))
}

/// Видимое окно этого класса с таким владельцем.
pub unsafe fn owned(owner: isize, class: PCWSTR) -> Option<HWND> {
    let mut at = None;
    while let Ok(h) = FindWindowExW(None, at, class, None) {
        if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).is_ok_and(|o| o.0 as isize == owner) {
            return Some(h);
        }
        at = Some(h);
    }
    None
}

/// Место справа от окна Windows, а если там тесно, слева.
unsafe fn beside(dialog: HWND, r: RECT, window: &WebviewWindow) -> (i32, i32) {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(dialog, MONITOR_DEFAULTTONEAREST), &mut m);
    let (width, height) = window.outer_size().map_or((356, 322), |s| (s.width as i32, s.height as i32));
    let work = m.rcWork;
    let x = if r.right + 8 + width <= work.right { r.right + 8 } else { r.left - 8 - width };
    (x.max(work.left), r.top.min(work.bottom - height).max(work.top))
}

#[tauri::command]
pub fn hint_list() -> Vec<Hint> {
    hints().clone()
}

#[tauri::command]
pub fn hint_password(id: String) -> Option<String> {
    hints().iter().find(|h| h.id == id).map(|h| h.password.clone())
}

#[tauri::command]
pub fn hint_copy(id: String, password: bool) -> Result<(), String> {
    let hint = hints().iter().find(|h| h.id == id).cloned().ok_or("Вход уже завершён")?;
    let text = if password { &hint.password } else { &hint.user };
    unsafe { copy(text) }.map_err(|e| format!("Не удалось скопировать: {}", e.message()))?;
    let now = Instant::now();
    *COPIED.lock().unwrap() = password.then(|| (now, hint.password.clone()));
    if password {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(60));
            // Пароль могли скопировать ещё раз, тогда минута идёт заново.
            let same = COPIED.lock().unwrap().as_ref().is_some_and(|c| c.0 == now);
            if same {
                forget_copied();
            }
        });
    }
    Ok(())
}

/// Страница подгоняет высоту окна под число карточек.
#[tauri::command]
pub fn hint_size(window: WebviewWindow, height: f64) {
    if window.label() == "hint" {
        let _ = window.set_size(tauri::LogicalSize::new(340.0, height.clamp(120.0, 700.0)));
    }
}

#[tauri::command]
pub fn hint_close(app: AppHandle) {
    if let Some(w) = app.get_webview_window("hint") {
        float(&w, false);
    }
}

/// Убирает пароль из буфера, если там до сих пор он. Номер содержимого для этого
/// не годится: его меняют и программы, которые только читают буфер.
pub fn forget_copied() {
    let Some((_, password)) = COPIED.lock().unwrap().take() else { return };
    unsafe {
        if open_clipboard().is_err() {
            return;
        }
        if text().is_some_and(|t| t == password) {
            let _ = EmptyClipboard();
        }
        let _ = CloseClipboard();
    }
}

/// Буфер бывает ненадолго занят другой программой.
unsafe fn open_clipboard() -> windows::core::Result<()> {
    for _ in 0..25 {
        if OpenClipboard(None).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    OpenClipboard(None)
}

/// Текст из буфера обмена.
pub fn clipboard() -> Option<String> {
    unsafe {
        open_clipboard().ok()?;
        let text = text();
        let _ = CloseClipboard();
        text
    }
}

/// Текст в уже открытом буфере.
unsafe fn text() -> Option<String> {
    let block = HGLOBAL(GetClipboardData(UNICODE_TEXT).ok()?.0);
    let at = GlobalLock(block).cast::<u16>();
    if at.is_null() {
        return None;
    }
    let all = std::slice::from_raw_parts(at, GlobalSize(block) / 2);
    let text = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
    let _ = GlobalUnlock(block);
    Some(text)
}

/// Кладёт текст в буфер с пометками, чтобы он не попал в журнал буфера и в облако.
unsafe fn copy(text: &str) -> windows::core::Result<()> {
    open_clipboard()?;
    let result = (|| {
        EmptyClipboard()?;
        let wide: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            put(RegisterClipboardFormatW(name), &0u32.to_le_bytes())?;
        }
        put(UNICODE_TEXT, &wide)
    })();
    let _ = CloseClipboard();
    result
}

unsafe fn put(format: u32, data: &[u8]) -> windows::core::Result<()> {
    let block = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
    std::ptr::copy_nonoverlapping(data.as_ptr(), GlobalLock(block).cast(), data.len());
    let _ = GlobalUnlock(block);
    SetClipboardData(format, Some(HANDLE(block.0))).map(drop).inspect_err(|_| {
        let _ = GlobalFree(Some(block));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Меняет буфер обмена, поэтому запускается отдельно: cargo test -- --ignored
    #[test]
    #[ignore]
    fn forgets_only_its_own_password() {
        let now = || unsafe {
            open_clipboard().unwrap();
            let t = text();
            let _ = CloseClipboard();
            t
        };
        let mark = |p: &str| *COPIED.lock().unwrap() = Some((Instant::now(), p.into()));
        let before = now();
        unsafe { copy("п@роль 1").unwrap() };
        mark("п@роль 1");
        assert_eq!(now().as_deref(), Some("п@роль 1"));
        forget_copied();
        assert_eq!(now(), None);
        // После нас скопировали другое: не трогаем.
        unsafe { copy("чужой текст").unwrap() };
        mark("п@роль 1");
        forget_copied();
        assert_eq!(now().as_deref(), Some("чужой текст"));
        unsafe { copy(before.as_deref().unwrap_or_default()).unwrap() };
    }
}
