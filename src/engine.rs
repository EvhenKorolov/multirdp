//! Сеансы: их окна, состояние и переподключение. Всё, кроме `post`, работает в главном потоке.
use crate::control::{Control, Event, Options};
use crate::{bar, hint, input, jump, notify, screens, screens::Screen, tray};
use multirdp_core::{domain, journal::Journal, policy, policy::Verdict, profiles::{Data, Profile, Spot, Store}, route::{self, Way}};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::sync::{atomic::{AtomicBool, AtomicIsize, Ordering}, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::IpHelper::NotifyAddrChange;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    /// Самый большой прямоугольник с пропорциями `of` посередине этого.
    fn inscribe(self, of: Rect) -> Rect {
        let k = (self.w as f64 / of.w.max(1) as f64).min(self.h as f64 / of.h.max(1) as f64);
        let (w, h) = ((of.w as f64 * k).round() as i32, (of.h as f64 * k).round() as i32);
        Rect { x: self.x + (self.w - w) / 2, y: self.y + (self.h - h) / 2, w, h }
    }
}

#[derive(Deserialize)]
pub struct Place {
    pub id: String,
    #[serde(flatten)]
    pub rect: Rect,
}

/// Где страница оставила место под рабочие столы, в физических пикселях.
#[derive(Deserialize, Default)]
pub struct Layout {
    pub cells: Vec<Place>,
    /// Размер всей сцены: с ним подключаемся, пока для сеанса нет места.
    pub area: (i32, i32),
    /// Сколько пикселей сверху закрывает выезжающая панель.
    pub cover: i32,
}

/// Куда перенести стол.
pub enum To {
    Name(String),
    /// На соседний монитор: 1 вправо, -1 влево.
    Step(i32),
}

pub enum Msg {
    Open { profile: Profile, password: Option<String>, grab_keys: bool },
    Password(String, String),
    Close(String),
    Retry(String),
    Focus(String),
    Detach(String),
    Attach(String),
    /// Перенести на другой монитор.
    Screen(String, To),
    /// Мониторы подключили, отключили или переставили.
    Screens,
    /// Показать на всех мониторах.
    Span(String),
    Toggle(String),
    Minimize(String),
    CtrlAltDel(String),
    /// Набрать текст из буфера обмена нажатиями клавиш.
    Paste(String),
    Layout(Layout),
    Full(bool),
    Hotkeys(bool),
    /// Клавиши быстрого перехода.
    Jump(bool),
    /// Панель стола во весь экран закреплена.
    Pin(bool),
    /// Название и метку поменяли: id, название, метка.
    Look(String, String, String),
    Rdp(String, u32, Event),
    /// None: порт отвечает. Иначе какой дорогой туда шли.
    Probe(String, u32, Option<Way>),
    Dead(String, u32),
    /// Как сервер называет себя и свой домен.
    Names(String, u32, Option<domain::Names>),
    /// Рабочий стол открылся через VPN.
    ViaVpn(String),
    NetChanged,
    /// Разослать состояние ещё раз: открылось новое окно.
    Refresh,
    Quit,
}

static INBOX: Mutex<VecDeque<Msg>> = Mutex::new(VecDeque::new());
static PUMP: AtomicIsize = AtomicIsize::new(0);
static STATUSES: Mutex<Vec<Status>> = Mutex::new(vec![]);
/// Последние снимки столов: главная страница и виджет открываются в разное время.
static SHOTS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
thread_local! {
    /// Компоненты, у которых ещё открыто окно Windows с паролем. Если удалить такой сразу,
    /// он будет ждать закрытия окна и остановит все остальные столы.
    static LEFT: RefCell<Vec<(Rc<Control>, Instant)>> = const { RefCell::new(Vec::new()) };
}
static WIDGET: AtomicBool = AtomicBool::new(false);
/// На экране есть виджет с картинками столов: снимки нужны и от невидимых сеансов.
static LIVE: AtomicBool = AtomicBool::new(false);

pub fn set_live(on: bool) {
    LIVE.store(on, Ordering::Relaxed);
}

pub fn statuses() -> Vec<Status> {
    STATUSES.lock().unwrap().clone()
}

pub fn widget_ready() -> bool {
    WIDGET.load(Ordering::Relaxed)
}

pub fn set_widget_ready(on: bool) {
    WIDGET.store(on, Ordering::Relaxed);
}

#[tauri::command]
pub fn shots() -> HashMap<String, String> {
    post(Msg::Refresh);
    SHOTS.lock().unwrap().clone().unwrap_or_default()
}

/// Ставит сообщение в очередь главного потока. Можно звать откуда угодно.
pub fn post(msg: Msg) {
    INBOX.lock().unwrap().push_back(msg);
    let pump = HWND(PUMP.load(Ordering::Relaxed) as _);
    let _ = unsafe { PostMessageW(Some(pump), WM_APP, WPARAM(0), LPARAM(0)) };
}

#[derive(Clone, Debug)]
enum Phase {
    /// Проверяем, отвечает ли сервер.
    Probing,
    Connecting,
    Connected { since: Instant },
    Waiting { until: Instant },
    Password,
    Stopped,
}

struct Session {
    id: String,
    host: HWND,
    /// Цветная полоса над столом с меткой.
    strip: HWND,
    /// Связь оборвалась: когда и сказали ли об этом уведомлением.
    lost: Cell<Option<Instant>>,
    told: Cell<bool>,
    profile: RefCell<Profile>,
    password: RefCell<String>,
    grab_keys: Cell<bool>,
    control: RefCell<Option<Rc<Control>>>,
    /// Номер попытки подключения: по нему отбрасываются запоздавшие события.
    gen: Cell<u32>,
    phase: RefCell<Phase>,
    note: RefCell<String>,
    attempt: Cell<u32>,
    was_up: Cell<bool>,
    asked: Cell<bool>,
    /// Окно с вопросом о сертификате, которое уже поставили на место.
    ushered: Cell<isize>,
    /// Сервер не берёт сохранённые пароли, спрашиваем окном Windows.
    prompt: Cell<bool>,
    /// Ждёт, пока закроется окно Windows для другого сервера.
    queued: Cell<bool>,
    /// Имена сервера и домена: подсказываем их, когда логин без домена не принят.
    names: RefCell<Option<domain::Names>>,
    /// Не включён ли VPN: "", "maybe" или "off".
    vpn: Cell<&'static str>,
    /// Когда окно Windows с паролем видели в последний раз.
    dialog_at: Cell<Instant>,
    park: HWND,
    /// Подключён сразу ко всем мониторам.
    multi: Cell<bool>,
    /// Уже разворачивался на все мониторы: второй раз сам не лезет.
    spanned: Cell<bool>,
    /// Уже открывался на запомненном мониторе.
    placed: Cell<bool>,
    net: Cell<(u32, i32)>,
    rect: Cell<Option<Rect>>,
    shown: Cell<bool>,
    /// Размер окна сеанса: по нему делается снимок.
    seen: Cell<(i32, i32)>,
    /// Своё окно, если сеанс вынесен из главного.
    window: Cell<Option<HWND>>,
    restore: Cell<Option<WINDOWPLACEMENT>>,
    /// Где сейчас панель у верхнего края и до какого времени показывать её без наведения.
    bar: Cell<Option<RECT>>,
    bar_until: Cell<Option<Instant>>,
    size: Cell<(i32, i32)>,
    resize_at: Cell<Option<Instant>>,
    shot_at: Cell<Instant>,
    guard_at: Cell<Instant>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: String,
    pub phase: &'static str,
    note: String,
    attempt: u32,
    retry_in: u64,
    up_for: u64,
    rtt: i32,
    quality: u32,
    pub detached: bool,
    multi: bool,
    names: Option<domain::Names>,
    vpn: &'static str,
}

/// Текст, который ещё набирается в рабочем столе.
struct Typing {
    id: String,
    left: VecDeque<u16>,
    started: bool,
    since: Instant,
}

struct Engine {
    app: AppHandle,
    main: HWND,
    pump: HWND,
    /// Окно за краем экрана. Пока главное спрятано, столы живут в нём, иначе они перестают рисоваться.
    park: HWND,
    parked: Cell<bool>,
    sessions: RefCell<Vec<Rc<Session>>>,
    /// Последняя раскладка: сеанс может появиться позже неё.
    cells: RefCell<Vec<Place>>,
    area: Cell<(i32, i32)>,
    cover: Cell<i32>,
    full: Cell<bool>,
    revealed: Cell<bool>,
    active: RefCell<String>,
    /// Фокус был в рабочем столе, когда окно потеряло активность.
    want_focus: Cell<bool>,
    front: Cell<bool>,
    hotkeys: Cell<bool>,
    registered: Cell<bool>,
    dirty: Cell<bool>,
    busy: Cell<bool>,
    /// Панели столов во весь экран закреплены.
    pin: Cell<bool>,
    typing: RefCell<Option<Typing>>,
}

thread_local!(static ENGINE: RefCell<Option<Rc<Engine>>> = const { RefCell::new(None) });

fn engine() -> Option<Rc<Engine>> {
    ENGINE.with(|e| e.try_borrow().ok()?.clone())
}

/// Невидимый сеанс не прячется, а уезжает за край окна: компонент не узнаёт, что его
/// не видно, и при возврате сразу показывает стол.
const AWAY: i32 = -20_000;

const HOST: PCWSTR = w!("MultiRDPHost");
/// Номер клавиш быстрого перехода.
const JUMP: i32 = 30;
const FRAME: PCWSTR = w!("MultiRDPFrame");
const STRIP: PCWSTR = w!("MultiRDPMark");
const PUMP_CLASS: PCWSTR = w!("MultiRDPPump");

pub fn start(app: AppHandle, main: HWND, hotkeys: bool) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        for (name, proc) in [(HOST, host_proc as WndProc), (FRAME, frame_proc), (STRIP, strip_proc), (PUMP_CLASS, pump_proc)] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: name,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                // Значок приложения, который кладёт в exe tauri-build.
                hIcon: LoadIconW(Some(instance), PCWSTR(32512 as _)).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&class);
        }
        // У контейнера WebView нет этого стиля, и страница закрашивает соседние окна,
        // даже те, что лежат выше неё.
        if let Ok(view) = FindWindowExW(Some(main), None, w!("WRY_WEBVIEW"), None) {
            let style = GetWindowLongW(view, GWL_STYLE);
            SetWindowLongW(view, GWL_STYLE, style | WS_CLIPSIBLINGS.0 as i32);
            let _ = SetWindowPos(view, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        // Полоска Tauri, за которую тянут верхний край окна, ничего не рисует. С этим стилем
        // она не вырезает кусок страницы, иначе там виден голый фон окна.
        if let Ok(edge) = FindWindowExW(Some(main), None, w!("TAURI_DRAG_RESIZE_BORDERS"), None) {
            let style = GetWindowLongW(edge, GWL_EXSTYLE);
            SetWindowLongW(edge, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as i32);
            let _ = SetWindowPos(edge, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        let pump = CreateWindowExW(
            WINDOW_EX_STYLE(0), PUMP_CLASS, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None,
            Some(instance), None,
        )?;
        PUMP.store(pump.0 as isize, Ordering::Relaxed);
        let park = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, PUMP_CLASS, w!(""), WS_POPUP | WS_CLIPCHILDREN, AWAY, 0, 1920, 1080, None, None,
            Some(instance), None,
        )?;
        let engine = Engine {
            app,
            main,
            pump,
            park,
            parked: Cell::new(false),
            sessions: Default::default(),
            cells: Default::default(),
            area: Cell::new((1280, 720)),
            cover: Cell::new(0),
            full: Cell::new(false),
            revealed: Cell::new(false),
            active: Default::default(),
            want_focus: Cell::new(false),
            front: Cell::new(false),
            hotkeys: Cell::new(hotkeys),
            registered: Cell::new(false),
            dirty: Cell::new(false),
            busy: Cell::new(false),
            pin: Cell::new(false),
            typing: RefCell::new(None),
        };
        ENGINE.with(|e| *e.borrow_mut() = Some(Rc::new(engine)));
        SetTimer(Some(pump), 1, 100, None);
    }
    std::thread::spawn(|| loop {
        // Ждёт, пока у компьютера изменится любой IP-адрес: Wi-Fi, VPN, выход из сна.
        if unsafe { NotifyAddrChange(std::ptr::null_mut(), std::ptr::null()) } != 0 {
            std::thread::sleep(Duration::from_secs(5));
        }
        std::thread::sleep(Duration::from_millis(500));
        post(Msg::NetChanged);
    });
    Ok(())
}

/// Открытое окно Windows этого подключения: с паролем или с вопросом о сертификате.
fn open_dialog(c: &Control) -> Option<HWND> {
    let owner = c.perch.0 as isize;
    unsafe { hint::dialog_of(owner).or_else(|| hint::owned(owner, w!("#32770"))) }
}

/// Просит закрыться окно или самое верхнее из открытых над ним. Закрыть нижнее первым нельзя:
/// компонент упал бы, вернувшись из верхнего.
fn dismiss(mut dialog: HWND) {
    unsafe {
        while let Some(above) = hint::owned(dialog.0 as isize, w!("#32770")) {
            dialog = above;
        }
        if IsWindowEnabled(dialog).as_bool() {
            // Как нажатие на крестик: на WM_CLOSE окно с паролем не отвечает.
            let _ = PostMessageW(Some(dialog), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
        }
    }
}

/// Цвет метки, как его хранит Windows: синий, зелёный, красный.
fn tint(mark: &str) -> Option<u32> {
    match mark {
        "work" => Some(0x003f36d9),
        "test" => Some(0x00d97b1f),
        _ => None,
    }
}

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe extern "system" fn pump_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP | WM_TIMER => {
            if let Some(e) = engine() {
                e.pump(msg == WM_TIMER);
            }
            LRESULT(0)
        }
        // Приходит окну-стоянке: окно для сообщений таких рассылок не получает.
        WM_DISPLAYCHANGE => {
            post(Msg::Screens);
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(e) = engine() {
                e.hotkey(wp.0 as i32);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Рамка вокруг компонента: её двигаем, прячем и переносим между окнами.
unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                let (w, h) = ((lp.0 & 0xffff) as i32, (lp.0 >> 16 & 0xffff) as i32);
                let _ = SetWindowPos(child, None, 0, 0, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                let _ = SetFocus(Some(child));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Полоса метки. Нажатия передаёт столу под ней, чтобы кнопки у верхнего края работали как обычно.
unsafe extern "system" fn strip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE..=WM_MBUTTONDBLCLK => {
            let owner = engine().and_then(|e| e.sessions.borrow().iter().find(|s| s.strip == hwnd).cloned());
            if let Some((host, target)) = owner.and_then(|s| Some((s.host, input::window(s.host)?))) {
                let mut p = [POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 }];
                MapWindowPoints(Some(hwnd), Some(target), &mut p);
                if msg != WM_MOUSEMOVE {
                    let _ = SetFocus(Some(host));
                }
                let _ = PostMessageW(Some(target), msg, wp, LPARAM((p[0].y as isize & 0xffff) << 16 | p[0].x as isize & 0xffff));
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let brush = CreateSolidBrush(COLORREF(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32));
            FillRect(dc, &r, brush);
            let _ = DeleteObject(brush.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Отдельное окно вынесенного сеанса.
unsafe extern "system" fn frame_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(e) = engine() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let session = e.sessions.borrow().iter().find(|s| s.window.get() == Some(hwnd)).cloned();
    let Some(s) = session else { return DefWindowProcW(hwnd, msg, wp, lp) };
    match msg {
        WM_SIZE => {
            if wp.0 as u32 != SIZE_MINIMIZED {
                s.lay(&e);
            }
            let _ = InvalidateRect(Some(hwnd), None, true);
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if s.shown.get() {
                let _ = SetFocus(Some(s.host));
            }
            LRESULT(0)
        }
        // На всех мониторах масштаб у каждого свой, размер окна от него не зависит.
        WM_DPICHANGED if s.restore.get().is_some() => LRESULT(0),
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            LRESULT(0)
        }
        // Окно перетащили мышью: запоминаем монитор.
        WM_EXITSIZEMOVE => {
            s.remember(&e);
            LRESULT(0)
        }
        // Закрытие окна не обрывает сеанс, а возвращает его на вкладку.
        WM_CLOSE => {
            post(Msg::Attach(s.id.clone()));
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !s.shown.get() {
                let mut text: Vec<u16> = s.headline().encode_utf16().collect();
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                let size = -(16 * GetDpiForWindow(hwnd) as i32 / 96);
                let font = CreateFontW(
                    size, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY, 0, w!("Segoe UI"),
                );
                let old = SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00aca498));
                DrawTextW(dc, &mut text, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl Session {
    fn new(e: &Engine, profile: Profile, password: String, grab_keys: bool) -> Result<Session> {
        let host = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0), HOST, w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, AWAY, 0,
                e.area.get().0, e.area.get().1, Some(e.main), None, Some(GetModuleHandleW(None)?.into()), None,
            )?
        };
        let strip = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE, STRIP, w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, AWAY, 0, 1, 1, Some(e.main), None,
                Some(GetModuleHandleW(None)?.into()), None,
            )?
        };
        Ok(Session {
            id: profile.id.clone(),
            host,
            strip,
            lost: Cell::new(None),
            told: Cell::new(false),
            prompt: Cell::new(profile.prompt),
            profile: RefCell::new(profile),
            password: RefCell::new(password),
            grab_keys: Cell::new(grab_keys),
            control: RefCell::new(None),
            gen: Cell::new(0),
            phase: RefCell::new(Phase::Stopped),
            note: RefCell::default(),
            attempt: Cell::new(0),
            was_up: Cell::new(false),
            asked: Cell::new(false),
            ushered: Cell::new(0),
            queued: Cell::new(false),
            names: RefCell::new(None),
            vpn: Cell::new(""),
            dialog_at: Cell::new(Instant::now()),
            park: e.park,
            multi: Cell::new(false),
            spanned: Cell::new(false),
            placed: Cell::new(false),
            net: Cell::new((0, 0)),
            rect: Cell::new(None),
            shown: Cell::new(false),
            seen: Cell::new((0, 0)),
            window: Cell::new(None),
            restore: Cell::new(None),
            bar: Cell::new(None),
            bar_until: Cell::new(None),
            size: Cell::new((0, 0)),
            resize_at: Cell::new(None),
            shot_at: Cell::new(Instant::now()),
            guard_at: Cell::new(Instant::now()),
        })
    }

    fn phase(&self) -> Phase {
        self.phase.borrow().clone()
    }

    fn connected(&self) -> bool {
        matches!(self.phase(), Phase::Connected { .. })
    }

    /// Пишет в журнал начало и конец работы и неудачные попытки.
    fn log(&self, e: &Engine, next: &Phase, note: &str) {
        let (was, up) = (self.connected(), matches!(next, Phase::Connected { .. }));
        let failed = matches!(next, Phase::Waiting { .. } | Phase::Stopped | Phase::Password) && !note.is_empty();
        let journal = e.app.state::<Mutex<Journal>>();
        let mut journal = journal.lock().unwrap();
        let name = self.profile.borrow().name.clone();
        match (was, up) {
            (false, true) => journal.up(&self.id, &name),
            (true, false) => journal.down(&self.id, if note.is_empty() { "Подключение начато заново" } else { note }),
            (false, false) if failed => journal.failed(&self.id, &name, note),
            _ => return,
        }
        drop(journal);
        let _ = e.app.emit("journal", ());
    }

    /// Запоминает то, что программа узнала о сервере сама.
    fn learn(&self, e: &Engine, change: impl FnOnce(&mut Data)) {
        let db = e.app.state::<Mutex<Store>>();
        let mut db = db.lock().unwrap();
        change(&mut db.data);
        let _ = db.save();
        drop(db);
        let _ = e.app.emit("learned", ());
    }

    fn headline(&self) -> String {
        let note = self.note.borrow();
        match self.phase() {
            Phase::Probing | Phase::Connecting if self.was_up.get() => "Переподключение…".into(),
            Phase::Probing | Phase::Connecting => "Подключение…".into(),
            Phase::Waiting { .. } => format!("{note}. Переподключение…"),
            Phase::Password => "Нужен пароль. Введите его в главном окне".into(),
            _ => note.clone(),
        }
    }

    fn set(&self, e: &Engine, phase: Phase, note: &str) {
        self.log(e, &phase, note);
        // Вышли сами, глядя на стол: сообщать не о чем.
        let own = matches!(phase, Phase::Stopped) && e.near();
        if self.connected() && !matches!(phase, Phase::Connected { .. }) && !note.is_empty() && !own {
            self.lost.set(Some(Instant::now()));
        }
        *self.phase.borrow_mut() = phase;
        *self.note.borrow_mut() = note.into();
        e.dirty.set(true);
        self.show(e);
        if let Some(window) = self.window.get() {
            let _ = unsafe { InvalidateRect(Some(window), None, true) };
        }
    }

    /// Убирает компонент. Поздние события от него отсеет новый номер попытки.
    fn drop_control(&self) {
        self.gen.set(self.gen.get() + 1);
        let old = self.control.borrow_mut().take();
        let Some(c) = old else { return };
        // Пока открыто окно Windows, компонент ждёт ответа внутри своего вызова: разрушать его нельзя.
        match open_dialog(&c) {
            Some(dialog) => unsafe {
                let _ = ShowWindow(c.hwnd, SW_HIDE);
                let _ = SetParent(c.hwnd, Some(self.park));
                dismiss(dialog);
                let ask = hint::owned(c.perch.0 as isize, w!("#32770")).is_some();
                let until = Instant::now() + Duration::from_secs(ask as u64);
                LEFT.with_borrow_mut(|l| l.push((c, until)));
            },
            None => c.disconnect(),
        }
    }

    fn slow(&self) -> bool {
        self.profile.borrow().slow
    }

    /// Сколько ждать ответа порта. На медленном канале пакет стоит в очереди за картинкой.
    fn patience(&self) -> Duration {
        Duration::from_secs(if self.slow() { 20 } else { 4 })
    }

    /// Проверяет в фоне, виден ли сервер, и сообщает, если он пропал. На медленной сети
    /// ответ может долго стоять за картинкой, поэтому попыток больше и паузы длиннее.
    fn guard(&self) {
        let (tries, pause, next) = if self.slow() { (5, 10, 120) } else { (3, 1, 30) };
        self.guard_at.set(Instant::now() + Duration::from_secs(next));
        let (id, gen, target, wait) = (self.id.clone(), self.gen.get(), self.profile.borrow().probe_target(), self.patience());
        std::thread::spawn(move || {
            for _ in 0..tries {
                if reachable(&target, wait) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(pause));
            }
            post(Msg::Dead(id, gen));
        });
    }

    /// Первый шаг подключения: отвечает ли порт. Так обрыв сети виден за секунды,
    /// а компонент не показывает собственных ошибок.
    fn probe(&self, e: &Engine) {
        self.drop_control();
        self.queued.set(false);
        let (id, gen, target) = (self.id.clone(), self.gen.get(), self.profile.borrow().probe_target());
        let wait = self.patience();
        self.set(e, Phase::Probing, "");
        std::thread::spawn(move || {
            let lost = (!reachable(&target, wait)).then(|| route::way(&target.0, target.1));
            post(Msg::Probe(id, gen, lost));
        });
    }

    /// Ждёт пароля. Когда окно закрыто, даём пару секунд: Windows может открыть его ещё раз.
    fn prompting(&self) -> bool {
        self.prompt.get() && matches!(self.phase(), Phase::Connecting) && self.dialog_at.get().elapsed() < Duration::from_secs(3)
    }

    fn connect(&self, e: &Engine) {
        // Несколько окон с паролем разом только запутают: спрашиваем по одному.
        if self.prompt.get() && e.prompting() {
            self.queued.set(true);
            return self.set(e, Phase::Probing, "Ждёт, пока закроется окно Windows для другого сервера");
        }
        self.queued.set(false);
        self.vpn.set("");
        self.dialog_at.set(Instant::now());
        // После отмены в окне Windows не показываем его по кругу.
        self.asked.set(self.prompt.get());
        // Сеанс может подключаться и в фоне, тогда берём размер всей сцены.
        let size = self.rect.get().map_or(e.area.get(), |r| (r.w, r.h));
        self.multi.set(self.profile.borrow().multimon && !self.slow() && unsafe { GetSystemMetrics(SM_CMONITORS) } > 1);
        self.size.set(size);
        self.seen.set(size);
        self.set(e, Phase::Connecting, if self.prompt.get() { "Вставьте пароль в окно Windows: этот сервер не принимает сохранённые" } else { "" });
        let _ = unsafe { SetWindowPos(self.host, None, 0, 0, size.0, size.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
        let (id, gen) = (self.id.clone(), self.gen.get());
        let result = Control::new(self.host, e.main, size, Box::new(move |ev| post(Msg::Rdp(id.clone(), gen, ev))))
            .and_then(|c| {
                let c = Rc::new(c);
                *self.control.borrow_mut() = Some(c.clone());
                let (profile, password) = (self.profile.borrow().clone(), self.password.borrow().clone());
                if self.prompt.get() {
                    tray::show_if_hidden(&e.app);
                }
                if self.prompt.get() && !password.is_empty() {
                    let user = profile.user.clone();
                    let hint = hint::Hint { id: self.id.clone(), name: profile.name.clone(), host: profile.host.clone(), user, password: password.clone() };
                    hint::show(&e.app, hint, c.perch);
                }
                let (size, dpi) = if self.multi.get() {
                    let r = desktop();
                    ((r.w, r.h), unsafe { GetDpiForWindow(e.main) })
                } else if profile.slow { (policy::small(size), 96) } else { (size, unsafe { GetDpiForWindow(self.host) }) };
                c.connect(Options {
                    profile: &profile,
                    password: &password,
                    size,
                    dpi,
                    grab_keys: self.grab_keys.get(),
                    prompt: self.prompt.get(),
                    multi: self.multi.get(),
                })
            });
        if let Err(err) = result {
            self.drop_control();
            self.set(e, Phase::Stopped, &format!("Не удалось запустить компонент Windows: {}", err.message()));
        }
    }

    /// Ставит вопрос о сертификате посреди окна со столом: Windows выбирает место сама и может
    /// промахнуться мимо экрана. Когда окно закрыто, возвращает фокус программе.
    fn usher(&self, e: &Engine) {
        let Some(c) = self.control.borrow().clone() else { return };
        unsafe {
            match hint::owned(c.perch.0 as isize, w!("#32770")) {
                Some(ask) if self.ushered.replace(ask.0 as isize) != ask.0 as isize => {
                    let (mut r, mut on) = (RECT::default(), RECT::default());
                    let near = self.window.get().unwrap_or(e.main);
                    let _ = (GetWindowRect(ask, &mut r), GetWindowRect(near, &mut on));
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(near, MONITOR_DEFAULTTONEAREST), &mut info);
                    let (work, w, h) = (info.rcWork, r.right - r.left, r.bottom - r.top);
                    let x = ((on.left + on.right - w) / 2).min(work.right - w).max(work.left);
                    let y = ((on.top + on.bottom - h) / 2).min(work.bottom - h).max(work.top);
                    let _ = SetWindowPos(ask, Some(HWND_TOP), x, y, 0, 0, SWP_NOSIZE);
                    if matches!(self.phase(), Phase::Connecting) {
                        self.set(e, Phase::Connecting, "Windows не знает сертификат сервера. Ответьте в её окне, доверять ли ему");
                    }
                }
                Some(_) => {}
                None => {
                    if self.ushered.replace(0) != 0 && matches!(self.phase(), Phase::Connecting) {
                        self.set(e, Phase::Connecting, "");
                    }
                    if GetForegroundWindow() == c.perch && open_dialog(&c).is_none() {
                        let _ = SetForegroundWindow(self.window.get().unwrap_or(e.main));
                    }
                }
            }
        }
    }

    fn retry_later(&self, e: &Engine, note: &str) {
        self.drop_control();
        let wait = policy::delay(self.attempt.get());
        self.attempt.set(self.attempt.get() + 1);
        self.set(e, Phase::Waiting { until: Instant::now() + wait }, note);
    }

    fn event(&self, e: &Engine, ev: Event) {
        match ev {
            Event::Connected => {
                hint::hide(&e.app, &self.id);
                self.was_up.set(true);
                self.vpn.set("");
                let (id, target) = (self.id.clone(), self.profile.borrow().probe_target());
                std::thread::spawn(move || {
                    if route::way(&target.0, target.1) == Way::Vpn {
                        post(Msg::ViaVpn(id));
                    }
                });
                self.set(e, Phase::Connected { since: Instant::now() }, "");
                self.guard_at.set(Instant::now() + Duration::from_secs(30));
                let mine = *e.active.borrow() == self.id && e.front.get();
                if !self.placed.replace(true) && !self.multi.get() && self.window.get().is_none() {
                    let spot = e.app.state::<Mutex<Store>>().lock().unwrap().data.spots.get(&self.id).cloned();
                    // Монитора может уже не быть, тогда стол остаётся в главном окне.
                    if let Some((spot, screen)) = spot.and_then(|p| Some((p.clone(), screens::all(e.main).into_iter().find(|s| s.name == p.screen)?))) {
                        self.open_window(e, Some(&screen), mine);
                        if spot.full {
                            self.toggle_full(e);
                        }
                    }
                }
                if mine {
                    if self.multi.get() && !self.spanned.get() {
                        self.span(e);
                    } else {
                        self.focus();
                    }
                }
                self.resize_at.set(Some(Instant::now() + Duration::from_millis(1500)));
                // Первый снимок для карточки, когда стол успеет нарисоваться.
                self.shot_at.set(Instant::now() - Duration::from_secs(12));
            }
            Event::LoggedIn => self.resize_at.set(Some(Instant::now() + Duration::from_millis(300))),
            Event::Asked => {
                self.asked.set(true);
                tray::show_if_hidden(&e.app);
            }
            Event::Network { quality, rtt } => {
                self.net.set((quality, rtt));
                e.dirty.set(true);
            }
            Event::Disconnected(code) => {
                hint::hide(&e.app, &self.id);
                let Some(c) = self.control.borrow().clone() else { return };
                let ext = c.extended_reason();
                let mut verdict = policy::verdict(code, ext, self.was_up.get());
                // Пользователь отказался доверять сертификату: не спрашиваем по кругу.
                if verdict == Verdict::Retry && self.asked.get() && !self.connected() {
                    verdict = Verdict::Failed;
                }
                let text = c.describe(code, ext);
                drop(c);
                match verdict {
                    Verdict::Retry => {
                        self.retry_later(e, if self.connected() { "Связь прервалась" } else { "Сервер не принял соединение" })
                    }
                    Verdict::Password => {
                        self.drop_control();
                        self.set(e, Phase::Password, "Сервер не принял логин или пароль");
                        // Второй попытки сами не делаем: она приблизила бы блокировку записи.
                        // Только спрашиваем у сервера имена, чтобы предложить полный логин.
                        if self.profile.borrow().bare_login() {
                            let (id, gen, target) = (self.id.clone(), self.gen.get(), self.profile.borrow().probe_target());
                            std::thread::spawn(move || post(Msg::Names(id, gen, domain::ask(&target.0, target.1))));
                        }
                    }
                    Verdict::Prompt if !self.prompt.replace(true) => {
                        // Дальше открываем окно Windows сразу, без заведомо напрасной попытки.
                        self.profile.borrow_mut().prompt = true;
                        self.learn(e, |d| d.profiles.iter_mut().filter(|p| p.id == self.id).for_each(|p| p.prompt = true));
                        self.probe(e)
                    }
                    Verdict::Prompt => {
                        self.drop_control();
                        self.set(e, Phase::Stopped, "Сервер требует вводить пароль при каждом входе");
                    }
                    Verdict::Ended(why) => {
                        self.drop_control();
                        self.set(e, Phase::Stopped, why);
                    }
                    Verdict::Failed => {
                        self.drop_control();
                        let text = if text.is_empty() { format!("Ошибка подключения, код {code}") } else { text };
                        self.set(e, Phase::Stopped, &text);
                    }
                }
            }
        }
    }

    fn focus(&self) {
        unsafe {
            if let Some(window) = self.window.get() {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            if self.shown.get() {
                let _ = SetFocus(Some(self.host));
            }
        }
    }

    fn has_focus(&self) -> bool {
        self.shown.get() && unsafe { IsChild(self.host, GetFocus()) }.as_bool()
    }

    fn place(&self, e: &Engine, rect: Rect) {
        if self.rect.replace(Some(rect)) != Some(rect) && (rect.w, rect.h) != self.size.get() {
            // Пока окно тянут, картинка масштабируется, разрешение меняем в конце.
            self.resize_at.set(Some(Instant::now() + Duration::from_millis(400)));
        }
        self.show(e);
    }

    /// Место стола в своём окне. Закреплённая панель стол не закрывает, а занимает строку над ним.
    fn lay(&self, e: &Engine) {
        let Some(window) = self.window.get() else { return };
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(window, &mut r) };
        let pinned = e.pin.get() && self.restore.get().is_some() && !self.multi.get();
        let top = if pinned { bar::HEIGHT * unsafe { GetDpiForWindow(window) } as i32 / 96 } else { 0 };
        self.place(e, Rect { x: 0, y: top, w: r.right, h: r.bottom - top });
    }

    /// Приводит видимость и положение окна к текущему состоянию.
    fn show(&self, e: &Engine) {
        let visible = self.connected() && self.rect.get().is_some_and(|r| r.w > 0 && r.h > 0);
        unsafe {
            if let (true, Some(r)) = (visible, self.rect.get()) {
                // Стол всех мониторов в окне другой формы: вписываем, а не растягиваем.
                let r = if self.multi.get() { r.inscribe(desktop()) } else { r };
                let cover = if self.window.get().is_some() { 0 } else { e.cover.get() };
                let region = (cover > 0).then(|| CreateRectRgn(0, cover, r.w, r.h));
                SetWindowRgn(self.host, region, true);
                self.seen.set((r.w, r.h));
                let _ = SetWindowPos(self.host, Some(HWND_TOP), r.x, r.y, r.w, r.h, SWP_NOACTIVATE);
                self.mark(Some(Rect { y: r.y + cover, ..r }));
            } else if self.shown.get() {
                self.mark(None);
                // После обрыва в окне уже пусто: оставляем прошлый снимок.
                if self.connected() {
                    self.shoot(e);
                }
                let had = self.has_focus();
                let _ = SetWindowPos(self.host, None, AWAY, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                if had {
                    let _ = SetFocus(Some(self.window.get().unwrap_or(e.main)));
                }
            }
        }
        self.shown.set(visible);
    }

    /// Ставит полосу метки у верхнего края стола или убирает её.
    fn mark(&self, at: Option<Rect>) {
        let color = tint(&self.profile.borrow().mark);
        unsafe {
            if let Ok(parent) = GetParent(self.host) {
                if GetParent(self.strip) != Ok(parent) {
                    let _ = SetParent(self.strip, Some(parent));
                }
            }
            match (at, color) {
                (Some(r), Some(color)) => {
                    SetWindowLongPtrW(self.strip, GWLP_USERDATA, color as isize);
                    let h = (4 * GetDpiForWindow(self.host) as i32 / 96).max(4);
                    let _ = SetWindowPos(self.strip, Some(HWND_TOP), r.x, r.y, r.w, h, SWP_NOACTIVATE);
                    let _ = InvalidateRect(Some(self.strip), None, true);
                }
                _ => drop(SetWindowPos(self.strip, None, AWAY, 0, 1, 1, SWP_NOZORDER | SWP_NOACTIVATE)),
            }
        }
    }

    /// Заголовок своего окна: название, а у стола с меткой ещё её цвет и слово.
    fn caption(&self) {
        let Some(window) = self.window.get() else { return };
        let p = self.profile.borrow();
        let word = match p.mark.as_str() { "work" => " (рабочий)", "test" => " (тестовый)", _ => "" };
        let title: Vec<u16> = format!("{}{word}", p.name).encode_utf16().chain([0]).collect();
        let back = tint(&p.mark).unwrap_or(0xffff_ffff);
        let text = if word.is_empty() { 0xffff_ffffu32 } else { 0x00ff_ffff };
        unsafe {
            let _ = SetWindowTextW(window, PCWSTR(title.as_ptr()));
            let _ = DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, &back as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(window, DWMWA_TEXT_COLOR, &text as *const _ as _, 4);
        }
    }

    /// Уменьшенный снимок стола для карточки и фона.
    fn shoot(&self, e: &Engine) {
        self.shot_at.set(Instant::now());
        let (w, h) = self.seen.get();
        if let Some(png) = capture(self.host, w, h) {
            use base64::Engine as _;
            let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
            let _ = e.app.emit("shot", (&self.id, &url));
            SHOTS.lock().unwrap().get_or_insert_default().insert(self.id.clone(), url);
        }
    }

    fn detach(&self, e: &Engine) {
        if self.window.get().is_none() {
            self.open_window(e, None, true);
        }
        self.focus();
        self.remember(e);
    }

    /// Запоминает, на каком мониторе своё окно, чтобы в следующий раз открыться там же.
    fn remember(&self, e: &Engine) {
        let Some(window) = self.window.get().filter(|_| !self.multi.get()) else { return };
        let spot = Spot { screen: screens::name_of(window), full: self.restore.get().is_some() };
        if e.app.state::<Mutex<Store>>().lock().unwrap().data.spots.get(&self.id) != Some(&spot) {
            self.learn(e, |d| drop(d.spots.insert(self.id.clone(), spot)));
        }
    }

    /// Переносит на другой монитор. Стол из главного окна занимает монитор целиком,
    /// вынесенный сохраняет свой вид.
    fn to_screen(&self, e: &Engine, to: To) {
        if self.multi.get() {
            let _ = e.app.emit("notice", "Этот стол и так занимает все мониторы");
            return;
        }
        let list = screens::all(e.main);
        let now = screens::name_of(self.window.get().unwrap_or(e.main));
        let target = match to {
            To::Name(name) => list.into_iter().find(|s| s.name == name),
            To::Step(step) => screens::next(&list, &now, step),
        };
        let Some(screen) = target else {
            let _ = e.app.emit("notice", "Второй монитор не найден");
            return;
        };
        let Some(window) = self.window.get() else {
            // Ещё не подключён: откроется там, когда войдёт.
            if !self.connected() {
                self.placed.set(false);
                return self.learn(e, |d| drop(d.spots.insert(self.id.clone(), Spot { screen: screen.name, full: true })));
            }
            self.placed.set(true);
            self.open_window(e, Some(&screen), true);
            self.toggle_full(e);
            self.focus();
            return self.remember(e);
        };
        unsafe {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if let Some(old) = self.restore.get() {
                let r = old.rcNormalPosition;
                // Из полного экрана окно вернётся уже на новом мониторе.
                place = old;
                place.rcNormalPosition = screens::fit(screen.work, (r.right - r.left, r.bottom - r.top), None);
                self.restore.set(Some(place));
                let r = screen.rect();
                let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER);
                self.bar.set(None);
                self.bar_until.set(Some(Instant::now() + Duration::from_secs(4)));
            } else {
                let _ = GetWindowPlacement(window, &mut place);
                let wide = place.showCmd == SW_SHOWMAXIMIZED.0 as u32;
                if wide || IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let mut r = RECT::default();
                let _ = GetWindowRect(window, &mut r);
                let from = monitor(window);
                let at = (r.left - from.left + screen.x, r.top - from.top + screen.y);
                let r = screens::fit(screen.work, (r.right - r.left, r.bottom - r.top), Some(at));
                let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER);
                if wide {
                    let _ = ShowWindow(window, SW_MAXIMIZE);
                }
            }
        }
        self.focus();
        self.remember(e);
    }

    /// Создаёт своё окно: на указанном мониторе или там, где решит Windows.
    fn open_window(&self, e: &Engine, on: Option<&Screen>, focus: bool) {
        unsafe {
            let dpi = GetDpiForWindow(e.main) as i32;
            let Ok(instance) = GetModuleHandleW(None) else { return };
            let (w, h) = (1200 * dpi / 96, 780 * dpi / 96);
            let (x, y, w, h) = on.map_or((CW_USEDEFAULT, CW_USEDEFAULT, w, h), |s| {
                let r = screens::fit(s.work, (w, h), None);
                (r.left, r.top, r.right - r.left, r.bottom - r.top)
            });
            let Ok(window) = CreateWindowExW(
                WINDOW_EX_STYLE(0), FRAME, w!(""), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, w, h, None, None, Some(instance.into()), None,
            ) else { return };
            let dark = 1i32;
            let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            self.window.set(Some(window));
            self.caption();
            let _ = SetParent(self.host, Some(window));
            self.lay(e);
            let _ = ShowWindow(window, if focus { SW_SHOW } else { SW_SHOWNOACTIVATE });
        }
        bar::prepare(&e.app, &self.id);
        e.dirty.set(true);
    }

    /// Занимает все мониторы.
    fn span(&self, e: &Engine) {
        self.spanned.set(true);
        if self.window.get().is_none() {
            self.open_window(e, None, true);
        }
        self.focus();
        if self.restore.get().is_none() {
            self.toggle_full(e);
        }
    }

    fn attach(&self, e: &Engine) {
        if let Some(window) = self.window.take() {
            bar::release(&e.app, &self.id);
            self.bar.set(None);
            self.rect.set(None);
            self.show(e);
            unsafe {
                let _ = SetParent(self.host, Some(e.main));
                // Вместе с окном пропала бы и полоса.
                let _ = SetParent(self.strip, Some(e.main));
                let _ = DestroyWindow(window);
            }
            self.restore.set(None);
            e.dirty.set(true);
        }
    }

    /// Полный экран для вынесенного окна.
    fn toggle_full(&self, e: &Engine) {
        let Some(window) = self.window.get() else { return };
        unsafe {
            if let Some(old) = self.restore.take() {
                SetWindowLongW(window, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE).0 as i32);
                let _ = SetWindowPlacement(window, &old);
                let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
            } else {
                let mut now = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(window, &mut now);
                self.restore.set(Some(now));
                // Сразу показываем панель: иначе непонятно, как отсюда выйти.
                self.bar_until.set(Some(Instant::now() + Duration::from_secs(4)));
                let r = if self.multi.get() {
                    let d = desktop();
                    RECT { left: d.x, top: d.y, right: d.x + d.w, bottom: d.y + d.h }
                } else {
                    monitor(window)
                };
                SetWindowLongW(window, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE).0 as i32);
                let _ = SetWindowPos(
                    window, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED,
                );
            }
        }
        self.lay(e);
    }

    fn status(&self) -> Status {
        let now = Instant::now();
        let (phase, retry_in, up_for) = match self.phase() {
            Phase::Probing | Phase::Connecting => ("connecting", 0, 0),
            Phase::Connected { since } => ("connected", 0, (now - since).as_secs()),
            Phase::Waiting { until } => ("waiting", until.saturating_duration_since(now).as_millis() as u64, 0),
            Phase::Password => ("password", 0, 0),
            Phase::Stopped => ("stopped", 0, 0),
        };
        let (quality, rtt) = self.net.get();
        Status {
            id: self.id.clone(),
            phase,
            note: self.note.borrow().clone(),
            attempt: self.attempt.get(),
            retry_in,
            up_for,
            rtt,
            quality,
            detached: self.window.get().is_some(),
            multi: self.multi.get(),
            names: self.names.borrow().clone(),
            vpn: self.vpn.get(),
        }
    }
}

impl Engine {
    fn find(&self, id: &str) -> Option<Rc<Session>> {
        self.sessions.borrow().iter().find(|s| s.id == id).cloned()
    }

    fn cell(&self, id: &str) -> Option<Rect> {
        self.cells.borrow().iter().find(|c| c.id == id).map(|c| c.rect)
    }

    fn all(&self) -> Vec<Rc<Session>> {
        self.sessions.borrow().clone()
    }

    /// Вызовы COM сами крутят цикл сообщений, поэтому вложенный вход сразу возвращается:
    /// очередь дочитает внешний.
    fn pump(&self, timer: bool) {
        if self.busy.replace(true) {
            return;
        }
        loop {
            let Some(msg) = INBOX.lock().unwrap().pop_front() else { break };
            self.handle(msg);
        }
        if timer {
            self.tick();
        }
        if self.dirty.take() {
            let list: Vec<Status> = self.all().iter().map(|s| s.status()).collect();
            let brief = |l: &[Status]| l.iter().map(|s| (s.id.clone(), s.phase, s.detached)).collect::<Vec<_>>();
            let old = std::mem::replace(&mut *STATUSES.lock().unwrap(), list.clone());
            if brief(&old) != brief(&list) {
                tray::update(&self.app);
            }
            let _ = self.app.emit("sessions", list);
        }
        self.busy.set(false);
    }

    fn handle(&self, msg: Msg) {
        match msg {
            Msg::Open { profile, password, grab_keys } => {
                let s = match self.find(&profile.id) {
                    Some(s) => {
                        if s.profile.borrow().host != profile.host {
                            *s.names.borrow_mut() = None;
                        }
                        *s.profile.borrow_mut() = profile;
                        if let Some(p) = password.clone() {
                            *s.password.borrow_mut() = p;
                        }
                        s.grab_keys.set(grab_keys);
                        if !matches!(s.phase(), Phase::Stopped | Phase::Password) {
                            return s.focus();
                        }
                        s.prompt.set(s.profile.borrow().prompt);
                        s
                    }
                    None => match Session::new(self, profile, password.clone().unwrap_or_default(), grab_keys) {
                        Ok(s) => {
                            let s = Rc::new(s);
                            s.rect.set(self.cell(&s.id));
                            self.sessions.borrow_mut().push(s.clone());
                            s
                        }
                        Err(_) => return,
                    },
                };
                s.attempt.set(0);
                s.was_up.set(false);
                s.spanned.set(false);
                s.placed.set(false);
                if password.is_none() && s.password.borrow().is_empty() && !s.prompt.get() {
                    s.set(self, Phase::Password, "");
                } else {
                    s.probe(self);
                }
            }
            Msg::Password(id, password) => {
                if let Some(s) = self.find(&id) {
                    *s.password.borrow_mut() = password;
                    s.attempt.set(0);
                    s.probe(self);
                }
            }
            Msg::Close(id) => {
                if let Some(s) = self.find(&id) {
                    s.attach(self);
                    s.drop_control();
                    s.set(self, Phase::Stopped, if s.connected() { "Вы отключились" } else { "" });
                    hint::hide(&self.app, &id);
                    self.sessions.borrow_mut().retain(|x| x.id != id);
                    SHOTS.lock().unwrap().get_or_insert_default().remove(&id);
                    bar::remove(&self.app, &id);
                    let _ = unsafe { DestroyWindow(s.strip) };
                    let _ = unsafe { DestroyWindow(s.host) };
                    self.dirty.set(true);
                }
            }
            Msg::Retry(id) => {
                if let Some(s) = self.find(&id) {
                    s.attempt.set(0);
                    s.probe(self);
                }
            }
            Msg::Focus(id) => {
                *self.active.borrow_mut() = id.clone();
                if let Some(s) = self.find(&id) {
                    s.focus();
                }
            }
            Msg::Detach(id) => {
                if let Some(s) = self.find(&id) {
                    s.detach(self);
                }
            }
            Msg::Screen(id, to) => {
                if let Some(s) = self.find(&id) {
                    s.to_screen(self, to);
                }
            }
            Msg::Screens => {
                for s in self.all() {
                    // Монитор отключили: Windows переносит окно, но размер полного экрана оставляет прежним.
                    if let Some(window) = s.window.get().filter(|_| s.restore.get().is_some() && !s.multi.get()) {
                        let r = monitor(window);
                        let _ = unsafe { SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
                        s.bar.set(None);
                    }
                }
                let _ = self.app.emit("screens", ());
            }
            Msg::Jump(on) => unsafe {
                let _ = UnregisterHotKey(Some(self.pump), JUMP);
                // Эти клавиши берём всегда: в них и смысл, что работают из любой программы.
                let ok = !on || RegisterHotKey(Some(self.pump), JUMP, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_M.0 as u32).is_ok();
                jump::set_ready(ok);
                if on && ok {
                    jump::prepare(&self.app);
                }
            },
            Msg::Pin(on) => {
                if self.pin.replace(on) != on {
                    for s in self.all() {
                        // Ширина панели другая: показываем её заново.
                        if s.bar.take().is_some() {
                            bar::hide(&self.app, &s.id);
                        }
                        s.lay(self);
                    }
                }
            }
            Msg::Look(id, name, mark) => {
                if let Some(s) = self.find(&id) {
                    let mut p = s.profile.borrow_mut();
                    (p.name, p.mark) = (name, mark);
                    drop(p);
                    s.caption();
                    s.show(self);
                }
            }
            Msg::Attach(id) => {
                if let Some(s) = self.find(&id) {
                    let was = s.window.get().is_some();
                    s.attach(self);
                    if was {
                        let _ = self.app.emit("attached", &id);
                    }
                    // Вернули в главное окно: в следующий раз откроется тоже в нём.
                    s.learn(self, |d| drop(d.spots.remove(&id)));
                }
            }
            Msg::Span(id) => {
                if let Some(s) = self.find(&id) {
                    s.span(self);
                }
            }
            Msg::Toggle(id) => {
                if let Some(s) = self.find(&id) {
                    s.toggle_full(self);
                    s.remember(self);
                }
            }
            Msg::Minimize(id) => {
                if let Some(window) = self.find(&id).and_then(|s| s.window.get()) {
                    let _ = unsafe { ShowWindow(window, SW_MINIMIZE) };
                }
            }
            Msg::CtrlAltDel(id) => {
                let c = self.find(&id).and_then(|s| s.control.borrow().clone());
                if let Some(c) = c {
                    let _ = c.send_ctrl_alt_del();
                }
            }
            Msg::Paste(id) => {
                let Some(s) = self.find(&id).filter(|s| s.connected()) else { return };
                let text = hint::clipboard().unwrap_or_default().replace("\r\n", "\n");
                let left: VecDeque<u16> = text.encode_utf16().collect();
                if left.is_empty() || left.len() > 10_000 {
                    let _ = self.app.emit("notice", if left.is_empty() { "В буфере обмена нет текста" } else { "Текст длиннее 10 000 знаков, нажатиями его не вставить" });
                    return;
                }
                s.focus();
                *self.typing.borrow_mut() = Some(Typing { id, left, started: false, since: Instant::now() });
            }
            Msg::Layout(l) => {
                self.area.set(l.area);
                self.cover.set(l.cover);
                *self.cells.borrow_mut() = l.cells;
                let all = self.all();
                let docked = || all.iter().filter(|s| s.window.get().is_none());
                // Сначала прячем лишние: снимок берётся с экрана, и новый стол на этом месте попал бы в него.
                for s in docked().filter(|s| self.cell(&s.id).is_none()) {
                    s.rect.set(None);
                    s.show(self);
                }
                for s in docked() {
                    if let Some(rect) = self.cell(&s.id) {
                        s.place(self, rect);
                    }
                }
            }
            Msg::Full(on) => {
                self.full.set(on);
                self.revealed.set(false);
            }
            Msg::Hotkeys(on) => self.hotkeys.set(on),
            Msg::Rdp(id, gen, ev) => {
                if let Some(s) = self.find(&id).filter(|s| s.gen.get() == gen) {
                    s.event(self, ev);
                }
            }
            Msg::Probe(id, gen, lost) => {
                if let Some(s) = self.find(&id).filter(|s| s.gen.get() == gen) {
                    let Some(way) = lost else { return s.connect(self) };
                    let known = self.app.state::<Mutex<Store>>().lock().unwrap().data.via_vpn.contains(&id);
                    s.vpn.set(match way {
                        Way::Vpn | Way::Near => "",
                        _ if known => "off",
                        Way::Lost => "maybe",
                        Way::NoName if !s.profile.borrow().host.contains('.') => "maybe",
                        _ => "",
                    });
                    s.retry_later(self, if way == Way::NoName { "Имя сервера не найдено" } else { "Сервер не отвечает" });
                }
            }
            Msg::Dead(id, gen) => {
                if let Some(s) = self.find(&id).filter(|s| s.gen.get() == gen && s.connected()) {
                    s.retry_later(self, "Связь прервалась");
                }
            }
            Msg::Names(id, gen, found) => {
                if let Some(s) = self.find(&id).filter(|s| s.gen.get() == gen) {
                    *s.names.borrow_mut() = found;
                    self.dirty.set(true);
                }
            }
            Msg::ViaVpn(id) => {
                let known = self.app.state::<Mutex<Store>>().lock().unwrap().data.via_vpn.contains(&id);
                if let Some(s) = self.find(&id).filter(|_| !known) {
                    s.learn(self, |d| d.via_vpn.push(id));
                }
            }
            Msg::NetChanged => {
                for s in self.all() {
                    match s.phase() {
                        // Сеть вернулась: не ждём конца паузы.
                        Phase::Waiting { .. } => {
                            s.attempt.set(0);
                            s.probe(self);
                        }
                        // Сеть сменилась под живым сеансом. Если сервер больше не виден,
                        // не ждём, пока это заметит TCP.
                        Phase::Connected { .. } => s.guard(),
                        _ => {}
                    }
                }
            }
            Msg::Refresh => self.dirty.set(true),
            Msg::Quit => {
                for s in self.all() {
                    s.drop_control();
                }
                self.app.state::<Mutex<Journal>>().lock().unwrap().close();
                hint::forget_copied();
                let left = LEFT.take();
                if !left.is_empty() {
                    // Обычный выход ждал бы, пока закроют окно Windows с паролем. Данные уже на диске.
                    std::mem::forget(left);
                    drop(self.app.remove_tray_by_id("main"));
                    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
                }
                self.app.exit(0);
            }
        }
    }

    fn dialog(&self) -> bool {
        let live = |s: &Rc<Session>| s.control.borrow().as_ref().is_some_and(|c| open_dialog(c).is_some());
        self.all().iter().any(live) || LEFT.with_borrow(|l| l.iter().any(|(c, _)| open_dialog(c).is_some()))
    }

    /// Открыто окно с паролем или вот-вот откроется.
    fn prompting(&self) -> bool {
        self.all().iter().any(|s| s.prompting()) || self.dialog()
    }

    fn tick(&self) {
        let now = Instant::now();
        self.park();
        let left = LEFT.with_borrow(|l| !l.is_empty());
        if (left || self.all().iter().any(|s| s.prompt.get() && matches!(s.phase(), Phase::Connecting))) && self.dialog() {
            self.all().iter().for_each(|s| s.dialog_at.set(now));
        }
        if left {
            // Разрушение окон может вернуться сюда же, поэтому список к тому времени уже свободен.
            // Вопрос о сертификате исчезает раньше, чем компонент заканчивает свой вызов, отсюда
            // запас времени. Окну с паролем он вреден: Windows успела бы открыть его снова.
            let over = |(c, until): &mut (Rc<Control>, Instant)| {
                if unsafe { hint::owned(c.perch.0 as isize, w!("#32770")) }.is_some() {
                    *until = now + Duration::from_secs(1);
                }
                open_dialog(c).is_none() && now >= *until
            };
            let done: Vec<_> = LEFT.with_borrow_mut(|l| l.extract_if(.., over).collect());
            drop(done);
            // Поверх вопроса мог быть открыт просмотр сертификата, а окно с паролем Windows может
            // открыть ещё раз: просим, пока не останется ни одного.
            let open: Vec<_> = LEFT.with_borrow(|l| l.iter().filter_map(|(c, _)| open_dialog(c)).collect());
            open.into_iter().for_each(dismiss);
        }
        for s in self.all() {
            s.usher(self);
            match s.phase() {
                Phase::Waiting { until } if now >= until => s.probe(self),
                Phase::Probing if s.queued.get() && !self.prompting() => s.connect(self),
                Phase::Connected { since } => {
                    if s.slow() {
                        // Компонент может пересоздать окно ввода, поэтому проверяем постоянно.
                        input::calm(s.host);
                    }
                    // Счётчик попыток сбрасывает только устойчивая связь.
                    if s.attempt.get() > 0 && now - since > Duration::from_secs(20) {
                        s.attempt.set(0);
                    }
                    if now >= s.guard_at.get() {
                        s.guard();
                    }
                    if s.resize_at.get().is_some_and(|t| now >= t) {
                        s.resize_at.set(None);
                        s.fit();
                    }
                    if s.shown.get() && now - s.shot_at.get() > Duration::from_secs(15) {
                        s.shoot(self);
                    }
                }
                _ => {}
            }
        }
        self.tell();
        self.type_on();
        self.track_focus();
        self.track_bar();
        if self.full.get() {
            self.track_edge();
        }
    }

    /// Активно одно из наших окон: главное или вынесенный стол.
    fn near(&self) -> bool {
        let top = unsafe { GetForegroundWindow() };
        top == self.main || self.all().iter().any(|s| s.window.get() == Some(top))
    }

    /// Сообщает об обрыве связи, если программа не на виду. Короткий сбой, который
    /// прошёл сам, не беспокоит, а несколько обрывов сразу складываются в одно уведомление.
    fn tell(&self) {
        let all = self.all();
        let names = |list: &[&Rc<Session>]| list.iter().map(|s| s.profile.borrow().name.clone()).collect::<Vec<_>>().join(", ");
        let only = |list: &[&Rc<Session>]| (list.len() == 1).then(|| list[0].id.clone());
        for s in all.iter().filter(|s| s.connected() && !s.told.get()) {
            s.lost.set(None);
        }
        let due = |s: &&Rc<Session>| !s.told.get() && s.lost.get().is_some_and(|t| t.elapsed() > Duration::from_secs(5));
        let gone: Vec<_> = all.iter().filter(due).collect();
        if !gone.is_empty() {
            // Ждём остальных: при обрыве сети столы замечают его не одновременно.
            if all.iter().any(|s| !s.told.get() && s.lost.get().is_some_and(|t| t.elapsed() <= Duration::from_secs(5))) && gone.iter().all(|s| s.lost.get().is_some_and(|t| t.elapsed() < Duration::from_secs(12))) {
                return;
            }
            let quiet = self.near() || !self.app.state::<Mutex<Store>>().lock().unwrap().data.settings.notify;
            gone.iter().for_each(|s| if quiet { s.lost.set(None) } else { s.told.set(true) });
            if !quiet {
                let retry = gone.iter().any(|s| matches!(s.phase(), Phase::Waiting { .. } | Phase::Probing | Phase::Connecting));
                let why = if retry { "Программа подключится снова сама.".into() } else { gone[0].note.borrow().clone() };
                notify::show(&self.app, &format!("Нет связи: {}", names(&gone)), &why, only(&gone));
            }
        }
        let told: Vec<_> = all.iter().filter(|s| s.told.get()).collect();
        if !told.is_empty() && told.iter().all(|s| s.connected()) {
            told.iter().for_each(|s| { s.told.set(false); s.lost.set(None) });
            if !self.near() {
                notify::show(&self.app, "Связь восстановлена", &names(&told), only(&told));
            }
        }
    }

    /// Набирает следующий кусок текста. Останавливаемся, как только пользователь ушёл из
    /// рабочего стола: так длинную вставку можно прервать.
    fn type_on(&self) {
        let mut typing = self.typing.borrow_mut();
        let Some(t) = typing.as_mut() else { return };
        let held = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        let ready = self.find(&t.id).is_some_and(|s| {
            s.connected() && s.has_focus() && unsafe { GetForegroundWindow() == GetAncestor(s.host, GA_ROOT) }
        });
        if !ready || held {
            // Сразу после нажатия кнопки фокус ещё в пути, а клавиши сочетания не отпущены.
            if !ready && t.started || t.since.elapsed() > Duration::from_secs(5) {
                let _ = self.app.emit("notice", "Вставка остановлена: рабочий стол перестал быть активным");
                *typing = None;
            }
            return;
        }
        t.started = true;
        t.since = Instant::now();
        let some = t.left.len().min(20);
        let units: Vec<u16> = t.left.drain(..some).collect();
        if let Some(s) = self.find(&t.id) {
            input::put(s.host, &units);
        }
        if t.left.is_empty() {
            *typing = None;
        }
    }

    /// Следит, какое окно активно: от этого зависят фокус и горячие клавиши.
    fn track_focus(&self) {
        let top = unsafe { GetForegroundWindow() };
        let ours = top == self.main;
        let any = ours || self.all().iter().any(|s| s.window.get() == Some(top));
        if any && self.hotkeys.get() != self.registered.get() || !any && self.registered.get() {
            self.register(any && self.hotkeys.get());
        }
        if ours && !self.front.get() && self.want_focus.get() {
            // Вынесенный стол не трогаем: он перехватил бы окно, в которое только что перешли.
            if let Some(s) = self.find(&self.active.borrow()).filter(|s| s.window.get().is_none()) {
                s.focus();
            }
        }
        if ours {
            let focused = self.all().into_iter().find(|s| s.window.get().is_none() && s.has_focus());
            self.want_focus.set(focused.is_some());
            if let Some(s) = focused {
                if *self.active.borrow() != s.id {
                    *self.active.borrow_mut() = s.id.clone();
                    let _ = self.app.emit("active", &s.id);
                }
            }
        }
        self.front.set(ours);
    }

    /// Во весь экран: курсор у верхнего края открывает панель.
    fn track_edge(&self) {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        let r = monitor(self.main);
        let inside = p.x >= r.left && p.x < r.right && p.y >= r.top;
        let bar = 44 * unsafe { GetDpiForWindow(self.main) } as i32 / 96;
        let reveal = self.front.get() && inside && p.y < r.top + if self.revealed.get() { bar } else { 2 };
        if self.revealed.replace(reveal) != reveal {
            let _ = self.app.emit("reveal", reveal);
        }
    }

    /// Ради картинок в виджете столы продолжают рисоваться, даже когда главное окно в трее.
    /// Медленную сеть не трогаем: там дорога каждая картинка.
    fn park(&self) {
        let gone = unsafe { !IsWindowVisible(self.main).as_bool() || IsIconic(self.main).as_bool() };
        let want = gone && LIVE.load(Ordering::Relaxed);
        if !want && !self.parked.get() {
            return;
        }
        if self.parked.replace(want) != want {
            let _ = unsafe { ShowWindow(self.park, if want { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
        for s in self.all().iter().filter(|s| s.window.get().is_none()) {
            let parent = if want && !s.slow() { self.park } else { self.main };
            unsafe {
                if GetAncestor(s.host, GA_PARENT) != parent {
                    let _ = SetParent(s.host, Some(parent));
                    s.show(self);
                }
            }
        }
    }

    /// То же для вынесенного окна во весь экран: своя панель поверх него.
    fn track_bar(&self) {
        let top = unsafe { GetForegroundWindow() };
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        for s in self.all() {
            let full = s.window.get().filter(|&w| s.restore.get().is_some() && !unsafe { IsIconic(w) }.as_bool());
            let Some(window) = full else {
                if s.bar.take().is_some() {
                    bar::hide(&self.app, &s.id);
                }
                continue;
            };
            let keep = self.pin.get() || top == window && s.bar_until.get().is_some_and(|t| Instant::now() < t);
            match s.bar.get() {
                Some(r) => {
                    let near = top == window && p.x >= r.left - 20 && p.x < r.right + 20 && p.y >= r.top && p.y < r.bottom + 8;
                    if !near && !keep {
                        s.bar.set(None);
                        bar::hide(&self.app, &s.id);
                    }
                }
                None => {
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info) };
                    // Стол на одном мониторе: панель нужна на нём, а не там, где сейчас мышь.
                    let screen = if s.multi.get() { info.rcMonitor } else { monitor(window) };
                    let middle = (screen.left + screen.right) / 2;
                    let edge = p.y >= screen.top && p.y < screen.top + 2 && (p.x - middle).abs() < (screen.right - screen.left) / 4;
                    if keep || top == window && edge {
                        s.bar.set(bar::show(&self.app, &s.id, window, screen, self.pin.get() && !s.multi.get()));
                        s.lay(self);
                    }
                }
            }
        }
    }

    /// Клавиши берём, только пока активно наше окно, чтобы не мешать другим программам.
    fn register(&self, on: bool) {
        let mods = MOD_CONTROL | MOD_ALT;
        let digits = (1..=9).map(|n| (n, 0x30 + n as u32));
        let keys = digits.chain([(20, VK_LEFT.0 as u32), (21, VK_RIGHT.0 as u32), (22, VK_RETURN.0 as u32), (23, VK_HOME.0 as u32), (24, VK_INSERT.0 as u32), (25, VK_LEFT.0 as u32), (26, VK_RIGHT.0 as u32)]);
        for (id, key) in keys {
            unsafe {
                // 25 и 26: те же стрелки с Shift.
                let mods = if id > 24 { mods | MOD_SHIFT } else { mods };
                let _ = if on { RegisterHotKey(Some(self.pump), id, mods | MOD_NOREPEAT, key) } else { UnregisterHotKey(Some(self.pump), id) };
            }
        }
        self.registered.set(on);
    }

    fn hotkey(&self, id: i32) {
        if id == JUMP {
            return jump::toggle(&self.app);
        }
        let top = unsafe { GetForegroundWindow() };
        if matches!(id, 24..=26) {
            let own = self.all().into_iter().find(|s| s.window.get() == Some(top));
            if let Some(s) = own.or_else(|| self.find(&self.active.borrow()).filter(|s| s.shown.get() && s.window.get().is_none())) {
                let id2 = s.id.clone();
                post(match id {
                    24 => Msg::Paste(id2),
                    25 => Msg::Screen(id2, To::Step(-1)),
                    _ => Msg::Screen(id2, To::Step(1)),
                });
            }
            return;
        }
        if id == 22 {
            if let Some(s) = self.all().iter().find(|s| s.window.get() == Some(top)) {
                return post(Msg::Toggle(s.id.clone()));
            }
        } else if top != self.main {
            let _ = unsafe { SetForegroundWindow(self.main) };
        }
        // Чей стол был впереди: от него считаются соседние.
        let from = self.all().iter().find(|s| s.window.get() == Some(top)).map(|s| s.id.clone());
        let _ = self.app.emit("hotkey", (id, from));
    }
}

impl Session {
    /// Просит сервер поменять разрешение под новый размер окна.
    fn fit(&self) {
        let Some(r) = self.rect.get() else { return };
        // Новое разрешение заставило бы сервер прислать весь стол заново, поэтому только масштаб.
        if self.slow() || self.multi.get() || (r.w, r.h) == self.size.get() || r.w < 200 || r.h < 200 {
            return;
        }
        let c = self.control.borrow().clone();
        if let Some(c) = c {
            if c.resize(r.w, r.h, unsafe { GetDpiForWindow(self.host) }).is_ok() {
                self.size.set((r.w, r.h));
            }
        }
    }
}

pub fn reachable((host, port): &(String, u16), wait: Duration) -> bool {
    let Ok(addrs) = (host.as_str(), *port).to_socket_addrs() else { return false };
    addrs.take(4).any(|a| TcpStream::connect_timeout(&a, wait).is_ok())
}

/// Общая область всех мониторов.
fn desktop() -> Rect {
    let m = |i| unsafe { GetSystemMetrics(i) };
    Rect { x: m(SM_XVIRTUALSCREEN), y: m(SM_YVIRTUALSCREEN), w: m(SM_CXVIRTUALSCREEN), h: m(SM_CYVIRTUALSCREEN) }
}

fn monitor(window: HWND) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info.rcMonitor
}

/// Снимок стола в PNG. PrintWindow гасит сам стол на экране, иногда надолго, поэтому сначала
/// берём картинку из окна. Через DirectX она так не читается, тогда остаётся только PrintWindow.
fn capture(window: HWND, w: i32, h: i32) -> Option<Vec<u8>> {
    grab(window, w, h, false).or_else(|| grab(window, w, h, true))
}

/// None, если картинки нет или она вся одного цвета.
fn grab(window: HWND, w: i32, h: i32, print: bool) -> Option<Vec<u8>> {
    if w < 16 || h < 16 {
        return None;
    }
    let tw = w.min(560);
    let th = (h * tw / w).max(1);
    let mut pixels = vec![0u8; (tw * th * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        let (full, small) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
        let (big_bmp, small_bmp) = (CreateCompatibleBitmap(screen, w, h), CreateCompatibleBitmap(screen, tw, th));
        let (old1, old2) = (SelectObject(full, big_bmp.into()), SelectObject(small, small_bmp.into()));
        let ok = if print {
            // 2 = PW_RENDERFULLCONTENT: без него содержимое DirectX выходит чёрным.
            let ok = PrintWindow(window, full, PRINT_WINDOW_FLAGS(2)).as_bool();
            let _ = RedrawWindow(Some(window), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
            ok
        } else {
            let dc = GetDC(Some(window));
            let ok = BitBlt(full, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY).is_ok();
            ReleaseDC(Some(window), dc);
            ok
        };
        SetStretchBltMode(small, HALFTONE);
        let _ = StretchBlt(small, 0, 0, tw, th, Some(full), 0, 0, w, h, SRCCOPY);
        SelectObject(small, old2);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: tw,
            biHeight: -th,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        GetDIBits(small, small_bmp, 0, th as u32, Some(pixels.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        SelectObject(full, old1);
        let _ = DeleteObject(big_bmp.into());
        let _ = DeleteObject(small_bmp.into());
        let _ = DeleteDC(full);
        let _ = DeleteDC(small);
        ReleaseDC(None, screen);
        if !ok {
            return None;
        }
    }
    let rgb: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    // Верхний край не считаем: там может быть полоса метки.
    let top = (th / 16 * tw) as usize;
    if rgb.as_chunks::<3>().0[top..].windows(2).all(|p| p[0] == p[1]) {
        return None;
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, tw as u32, th as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::Rect;

    #[test]
    fn wide_desktop_fits_any_window() {
        let at = |x, y, w, h| Rect { x, y, w, h };
        let two = at(-1920, 0, 3840, 1200);
        assert_eq!(at(256, 40, 960, 700).inscribe(two), at(256, 240, 960, 300));
        assert_eq!(at(0, 0, 960, 150).inscribe(two), at(240, 0, 480, 150));
        assert_eq!(at(0, 0, 3840, 1200).inscribe(two), at(0, 0, 3840, 1200));
    }
}
