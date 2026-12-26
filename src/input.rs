//! Бережёт исходящую сторону медленного канала.
//!
//! Мышь: каждое движение уходит на сервер, а за ним в очереди стоят нажатия клавиш.
//! Указатель рисует сам компьютер, так что серверу хватает места, где мышь остановилась.
//!
//! Клавиши: заголовки пакета весят в десятки раз больше нажатия. Первое нажатие уходит
//! сразу, следующие в пределах `BATCH` складываются в один пакет.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Столько мышь должна стоять, чтобы сервер узнал её место.
const REST: u32 = 200;
/// При перетаскивании сервер должен видеть путь, но не каждый пиксель.
const DRAG: Duration = Duration::from_millis(250);
/// За это время по каналу в 300 байт/с проходит один пакет с нажатиями.
const BATCH: Duration = Duration::from_millis(250);
/// Метка «уже отлежалось» в неиспользуемом бите lParam.
const READY: isize = 1 << 26;
/// VK_PACKET: вместо клавиши передаётся готовый знак.
const PACKET: usize = 0xE7;
const MOVE_TIMER: usize = 0x4d52;
const KEY_TIMER: usize = 0x4d53;

struct Hooked {
    old: isize,
    /// Последнее движение, которое сервер ещё не видел.
    held: Option<(WPARAM, LPARAM)>,
    sent: Instant,
    keys: Vec<(u32, WPARAM, LPARAM)>,
    keys_at: Instant,
}

/// Окно ввода живёт в потоке компонента, поэтому состояние общее.
static HOOKED: LazyLock<Mutex<HashMap<isize, Hooked>>> = LazyLock::new(Default::default);

unsafe fn is_input(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut name) as usize;
    name[..n] == *w!("IHWindowClass").as_wide()
}

/// Окно, в котором компонент принимает мышь и клавиши.
pub fn window(host: HWND) -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        let input = is_input(hwnd);
        if input {
            *(found.0 as *mut HWND) = hwnd;
        }
        (!input).into()
    }
    let mut to = HWND::default();
    let _ = unsafe { EnumChildWindows(Some(host), Some(each), LPARAM(&raw mut to as isize)) };
    (!to.is_invalid()).then_some(to)
}

/// Набирает текст в рабочем столе. Знак компонент берёт из старшей половины lParam сообщения
/// с кодом VK_PACKET и отправляет серверу как есть, поэтому раскладка клавиатуры не важна.
/// Сообщения идут прямо в окно ввода: в чужую программу текст не попадёт.
pub fn put(host: HWND, units: &[u16]) {
    let Some(to) = window(host) else { return };
    for &unit in units {
        let (key, high) = match unit {
            0x0A => (0x0D, 0x1C),
            0x09 => (0x09, 0x0F),
            _ => (PACKET, unit as u32),
        };
        let (down, up) = (high << 16 | 1, high << 16 | 1 | if key == PACKET { 0 } else { 3 << 30 });
        unsafe {
            let _ = PostMessageW(Some(to), WM_KEYDOWN, WPARAM(key), LPARAM(down as i32 as isize));
            let _ = PostMessageW(Some(to), WM_KEYUP, WPARAM(key), LPARAM(up as i32 as isize));
        }
    }
}

/// Ставит фильтр на окна ввода внутри `host`. Повторный вызов ничего не меняет.
pub fn calm(host: HWND) {
    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
        if is_input(hwnd) {
            let mut all = HOOKED.lock().unwrap();
            if let std::collections::hash_map::Entry::Vacant(slot) = all.entry(hwnd.0 as isize) {
                // Замок держим до конца: первое сообщение может прийти раньше записи.
                let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, filter as *const () as isize);
                if old != 0 {
                    let now = Instant::now();
                    slot.insert(Hooked { old, held: None, sent: now, keys: Vec::new(), keys_at: now });
                }
            }
        }
        true.into()
    }
    let _ = unsafe { EnumChildWindows(Some(host), Some(each), LPARAM(0)) };
}

unsafe extern "system" fn filter(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let key = hwnd.0 as isize;
    let mut all = HOOKED.lock().unwrap();
    let Some(h) = all.get_mut(&key) else {
        drop(all);
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let old: WNDPROC = std::mem::transmute(h.old);
    let mut pass = (msg, wp, lp);
    let mut first = Vec::new();
    match msg {
        WM_MOUSEMOVE => {
            let drag = wp.0 & 0x73 != 0;
            if !drag || h.sent.elapsed() < DRAG {
                h.held = Some((wp, lp));
                drop(all);
                SetTimer(Some(hwnd), MOVE_TIMER, REST, None);
                return LRESULT(0);
            }
            h.sent = Instant::now();
            h.held = None;
        }
        WM_TIMER if wp.0 == MOVE_TIMER => {
            let _ = KillTimer(Some(hwnd), MOVE_TIMER);
            let Some((wp, lp)) = h.held.take() else { return LRESULT(0) };
            h.sent = Instant::now();
            pass = (WM_MOUSEMOVE, wp, lp);
        }
        // Готовый текст и так идёт пачками, а знак занимает бит нашей метки.
        WM_KEYDOWN | WM_KEYUP if wp.0 == PACKET => {}
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP if lp.0 & READY != 0 => pass.2 = LPARAM(lp.0 & !READY),
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            let since = h.keys_at.elapsed();
            if !h.keys.is_empty() || since < BATCH {
                if h.keys.is_empty() {
                    SetTimer(Some(hwnd), KEY_TIMER, (BATCH - since).as_millis().max(10) as u32, None);
                }
                h.keys.push(pass);
                return LRESULT(0);
            }
            h.keys_at = Instant::now();
        }
        WM_TIMER if wp.0 == KEY_TIMER => {
            let _ = KillTimer(Some(hwnd), KEY_TIMER);
            let keys = std::mem::take(&mut h.keys);
            h.keys_at = Instant::now();
            // Компонент складывает в один пакет то, что застал в очереди сообщений,
            // поэтому возвращаем нажатия туда, а не вызываем обработчик напрямую.
            for (msg, wp, lp) in keys {
                let _ = PostMessageW(Some(hwnd), msg, wp, LPARAM(lp.0 | READY));
            }
            return LRESULT(0);
        }
        // Щелчок сам несёт место, прежнее движение уже не нужно. Набранное раньше щелчка
        // или потери фокуса должно и уйти раньше.
        WM_LBUTTONDOWN..=WM_MOUSEHWHEEL | WM_KILLFOCUS => {
            if !matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
                h.held = None;
            }
            first = std::mem::take(&mut h.keys);
        }
        WM_NCDESTROY => {
            all.remove(&key);
        }
        _ => {}
    }
    drop(all);
    for (msg, wp, lp) in first {
        CallWindowProcW(old, hwnd, msg, wp, lp);
    }
    CallWindowProcW(old, hwnd, pass.0, pass.1, pass.2)
}
