//! Стекло под виджетом: своё окно сразу за ним. Страница виджета прозрачная и рисует только
//! содержимое, а здесь видно преломлённый рабочий стол. WebView так не умеет.
use crate::glass::{Glass, Wave};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MultiRdpGlass");
/// Поле вокруг карточки под тень и скругление, в точках при 96 DPI.
const MARGIN: f32 = 22.0;
const RADIUS: f32 = 24.0;
/// Доля собственного цвета стекла для трёх уровней прозрачности.
const DENSITY: [f32; 3] = [0.42, 0.64, 0.84];
const WAVE_SECS: f32 = 1.9;
const WM_POKE: u32 = WM_APP + 1;

static WIDGET: AtomicIsize = AtomicIsize::new(0);
static PANE: AtomicIsize = AtomicIsize::new(0);
static LEVEL: AtomicU8 = AtomicU8::new(1);
static DARK: AtomicBool = AtomicBool::new(true);
/// Цвет запрошенной волны, 0: волны нет.
static WAVE: AtomicU32 = AtomicU32::new(0);

fn pane() -> Option<HWND> {
    Some(PANE.load(Relaxed)).filter(|h| *h != 0).map(|h| HWND(h as _))
}

fn poke() {
    if let Some(h) = pane() {
        let _ = unsafe { PostMessageW(Some(h), WM_POKE, WPARAM(0), LPARAM(0)) };
    }
}

/// Окно виджета, под которым держать стекло.
pub fn attach(app: &AppHandle, widget: HWND) {
    WIDGET.store(widget.0 as isize, Relaxed);
    if PANE.load(Relaxed) == 0 {
        let app = app.clone();
        std::thread::spawn(move || unsafe { run(app) });
    }
    poke();
}

pub fn detach() {
    WIDGET.store(0, Relaxed);
    poke();
}

pub fn set_level(level: u8) {
    if LEVEL.swap(level.min(2), Relaxed) != level.min(2) {
        poke();
    }
}

/// Виджет сдвинули или показали: стекло едет сразу, не дожидаясь своего кадра.
pub fn follow() {
    let (Some(pane), widget) = (pane(), HWND(WIDGET.load(Relaxed) as _)) else { return };
    let mut r = RECT::default();
    unsafe {
        if GetWindowRect(widget, &mut r).is_ok() {
            let m = margin(widget);
            let _ = SetWindowPos(pane, None, r.left - m, r.top - m, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
    poke();
}

/// Под стеклом темно: страница берёт светлый текст.
#[tauri::command]
pub fn glass_dark() -> bool {
    DARK.load(Relaxed)
}

/// Цветная волна: стол подключился или потерял связь.
#[tauri::command]
pub fn widget_wave(good: bool) {
    WAVE.store(if good { 0x2FC26B } else { 0xF0605A }, Relaxed);
    poke();
}

unsafe fn margin(widget: HWND) -> i32 {
    (MARGIN * GetDpiForWindow(widget).max(96) as f32 / 96.0) as i32
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe fn run(app: AppHandle) {
    let Ok(instance) = GetModuleHandleW(None) else { return };
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, ..Default::default() });
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, None, None,
        Some(instance.into()), None,
    ) else { return };
    // Иначе стекло снимало бы само себя вместо того, что за ним.
    let see = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
    PANE.store(hwnd.0 as isize, Relaxed);
    let mut state = Pane { app, hwnd, see, surface: None, dark: 1.0, goal: 1.0, level: 1, wave: None, quiet: 0, shown: false };
    SetTimer(Some(hwnd), 1, 33, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        if msg.message == WM_TIMER || msg.message == WM_POKE {
            // Пока рисовали прошлый кадр, просьб могло накопиться много, хватит одного.
            while PeekMessageW(&mut msg, Some(hwnd), WM_POKE, WM_POKE, PM_REMOVE).as_bool() {}
            SetTimer(Some(hwnd), 1, state.frame(), None);
        } else {
            DispatchMessageW(&msg);
        }
    }
}

/// Картинка в памяти, доступная и GDI, и напрямую как пиксели.
struct Canvas { dc: HDC, bmp: HBITMAP, old: HGDIOBJ, bits: *mut u32, len: usize }

impl Canvas {
    unsafe fn new(w: usize, h: usize) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32),
                biPlanes: 1, biBitCount: 32, ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bmp.into());
        Ok(Self { dc, bmp, old, bits: bits.cast(), len: w * h })
    }

    fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Surface { size: (i32, i32, u32), glass: Glass, back: Canvas, out: Canvas, bg: Vec<u32> }

struct Pane {
    app: AppHandle,
    hwnd: HWND,
    /// Можно снимать экран за виджетом.
    see: bool,
    surface: Option<Surface>,
    dark: f32,
    goal: f32,
    level: u8,
    wave: Option<(Instant, [f32; 3])>,
    quiet: u32,
    shown: bool,
}

impl Pane {
    /// Рисует кадр, если что-то изменилось, и возвращает паузу до следующего в мс.
    unsafe fn frame(&mut self) -> u32 {
        let widget = HWND(WIDGET.load(Relaxed) as _);
        if widget.is_invalid() || !IsWindowVisible(widget).as_bool() {
            if std::mem::take(&mut self.shown) {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return 300;
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(widget, &mut r);
        let (dpi, m) = (GetDpiForWindow(widget).max(96), margin(widget));
        let size = (r.right - r.left, r.bottom - r.top, dpi);
        if size.0 < 40 || size.1 < 40 {
            return 100;
        }
        let fresh = self.surface.as_ref().is_none_or(|s| s.size != size);
        if fresh {
            self.surface = Surface::new(size, m).ok();
        }
        let Some(mut s) = self.surface.take() else { return 1000 };
        let changed = self.grab(&mut s, r.left - m, r.top - m, fresh);
        self.quiet = if changed { 0 } else { self.quiet + 1 };

        let color = WAVE.swap(0, Relaxed);
        if color != 0 {
            self.wave = Some((Instant::now(), [16, 8, 0].map(|o| (color >> o & 255) as f32)));
        }
        let level = LEVEL.load(Relaxed);
        let moving = self.wave.is_some() || self.dark != self.goal;
        if changed || moving || level != self.level || !self.shown {
            self.level = level;
            self.compose(&mut s);
            let size = SIZE { cx: s.glass.w as i32, cy: s.glass.h as i32 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let at = POINT { x: r.left - m, y: r.top - m };
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(s.out.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
        self.surface = Some(s);
        // Держимся сразу за виджетом, что бы ни происходило с порядком окон.
        if !self.shown || GetWindow(widget, GW_HWNDNEXT).ok() != Some(self.hwnd) {
            let _ = SetWindowPos(self.hwnd, Some(widget), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            self.shown = true;
        }
        if moving || self.quiet < 15 { 33 } else { 200 }
    }

    /// Снимает экран за виджетом. Возвращает, изменился ли фон.
    unsafe fn grab(&mut self, s: &mut Surface, x: i32, y: i32, fresh: bool) -> bool {
        if self.see {
            let screen = GetDC(None);
            let ok = BitBlt(s.back.dc, 0, 0, s.glass.w as i32, s.glass.h as i32, Some(screen), x, y, SRCCOPY).is_ok();
            ReleaseDC(None, screen);
            // Экран недоступен, например при блокировке: оставляем прошлый фон.
            if !ok && !fresh {
                return false;
            }
        } else if fresh {
            let n = (s.glass.w + s.glass.h) as f32;
            let w = s.glass.w;
            for (i, p) in s.back.pixels().iter_mut().enumerate() {
                let t = (i % w + i / w) as f32 / n;
                let c = |a: f32, b: f32| (a + (b - a) * t) as u32;
                *p = c(150.0, 226.0) << 16 | c(196.0, 188.0) << 8 | c(255.0, 240.0);
            }
        }
        let same = s.back.pixels().iter().zip(&s.bg).all(|(a, b)| a | 0xFF00_0000 == *b);
        if same {
            return false;
        }
        for (b, a) in s.bg.iter_mut().zip(s.back.pixels().iter()) {
            *b = a | 0xFF00_0000;
        }
        let light = s.glass.set_background(&s.bg);
        // Зазор между порогами, чтобы стекло не мигало на среднем по яркости фоне.
        let goal = if light > 0.55 { 0.0 } else if light < 0.45 { 1.0 } else { self.goal };
        if goal != self.goal {
            self.goal = goal;
            DARK.store(goal > 0.5, Relaxed);
            let _ = self.app.emit("glass", goal > 0.5);
        }
        true
    }

    fn compose(&mut self, s: &mut Surface) {
        self.dark += (self.goal - self.dark).clamp(-0.12, 0.12);
        let wave = self.wave.map(|(t, c)| (t.elapsed().as_secs_f32() / WAVE_SECS, c)).filter(|(t, _)| *t < 1.0);
        if wave.is_none() {
            self.wave = None;
        }
        let wave = wave.map(|(t, color)| Wave {
            level: 1.0 - (1.0 - (t / 0.65).min(1.0)).powi(3),
            alpha: 0.6 * (1.0 - ((t - 0.45) / 0.55).max(0.0)),
            phase: t,
            color,
        });
        s.glass.draw(&s.bg, s.out.pixels(), self.dark, DENSITY[self.level.min(2) as usize], wave);
        s.glass.finish(s.out.pixels());
    }
}

impl Surface {
    unsafe fn new(size: (i32, i32, u32), margin: i32) -> Result<Self> {
        let glass = Glass::new(size.0 as usize, size.1 as usize, margin as usize, RADIUS, size.2 as f32 / 96.0);
        let (w, h) = (glass.w, glass.h);
        Ok(Self { size, glass, back: Canvas::new(w, h)?, out: Canvas::new(w, h)?, bg: vec![0; w * h] })
    }
}
