//! Быстрый переход: окошко поиска поверх любой программы.
use crate::screens;
use std::sync::atomic::{AtomicBool, Ordering};
use multirdp_core::profiles::Store;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LIST: (f64, f64) = (560.0, 424.0);
const DECK: (f64, f64) = (920.0, 480.0);
/// Клавиши удалось занять: их могла раньше взять другая программа.
static READY: AtomicBool = AtomicBool::new(true);

pub fn set_ready(on: bool) {
    READY.store(on, Ordering::Relaxed);
}

pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("jump").or_else(|| {
        WebviewWindowBuilder::new(app, "jump", WebviewUrl::App("jump.html".into()))
            .title("MultiRDP: быстрый переход")
            .inner_size(DECK.0, DECK.1)
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .build()
            .ok()
    })
}

/// Готовит окно заранее, чтобы первое нажатие не ждало. Из главного потока WebView2 создавать нельзя.
pub fn prepare(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || drop(window(&app)));
}

/// Показывает окно на том мониторе, где мышь. Повторное нажатие прячет.
pub fn toggle(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(w) = window(&app) else { return };
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
        let list = app.state::<Mutex<Store>>().lock().unwrap().data.settings.jump_view == "list";
        let (width, height) = if list { LIST } else { DECK };
        let r = screens::under_cursor();
        // Дважды: на мониторе с другим масштабом размер окна меняется после переноса.
        for _ in 0..2 {
            let _ = w.set_size(LogicalSize::new(width, height));
            let size = w.outer_size().unwrap_or_default();
            let _ = w.set_position(PhysicalPosition::new((r.left + r.right - size.width as i32) / 2, r.top + (r.bottom - r.top) / 6));
        }
        let _ = w.emit("jump", ());
        let _ = w.show();
        let _ = w.set_focus();
    });
}

#[tauri::command]
pub fn open_jump(app: AppHandle) {
    toggle(&app);
}
