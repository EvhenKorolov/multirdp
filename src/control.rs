//! Компонент Windows для удалённого рабочего стола (mstscax.dll) внутри нашего окна.
use multirdp_core::profiles::Profile;
use std::{ffi::c_void, mem::ManuallyDrop, ptr};
use windows::core::{implement, interface, w, IUnknown, Interface, Result, BSTR, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// MsRdpClient10NotSafeForScripting: есть в Windows 10 и новее.
const CLIENT: GUID = GUID::from_u128(0xa0c63c30_f08d_4ab4_907c_34905d770c7d);
const NON_SCRIPTABLE: GUID = GUID::from_u128(0x2f079c4c_87b2_4afd_97ab_20cdb43038ae);
const NON_SCRIPTABLE5: GUID = GUID::from_u128(0x4f6996d5_d7b1_412c_b0ff_063718566907);
const EXTENDED: GUID = GUID::from_u128(0x302d8188_0052_4807_806a_362b628f9ac5);

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Connected,
    LoggedIn,
    Disconnected(i32),
    /// Windows открыла своё окно: с паролем или с вопросом о сертификате.
    Asked,
    Network { quality: u32, rtt: i32 },
}

#[interface("336d5562-efa8-482e-8cb3-c5c0fc7a7db6")]
unsafe trait IMsTscAxEvents: IDispatch {}

#[implement(IMsTscAxEvents)]
struct Sink(Box<dyn Fn(Event)>);

impl IMsTscAxEvents_Impl for Sink_Impl {}

impl IDispatch_Impl for Sink_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self, id: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, params: *const DISPPARAMS, _: *mut VARIANT,
        _: *mut EXCEPINFO, _: *mut u32,
    ) -> Result<()> {
        // Аргументы COM передаёт в обратном порядке.
        let int = |i: u32| unsafe {
            let p = params.as_ref()?;
            let at = p.cArgs.checked_sub(i + 1)?;
            i32::try_from(&*p.rgvarg.add(at as usize)).ok()
        };
        match id {
            2 => (self.0)(Event::Connected),
            3 => (self.0)(Event::LoggedIn),
            4 => (self.0)(Event::Disconnected(int(0).unwrap_or(0))),
            18 => (self.0)(Event::Asked),
            32 => (self.0)(Event::Network { quality: int(0).unwrap_or(0) as u32, rtt: int(2).unwrap_or(0) }),
            _ => {}
        }
        Ok(())
    }
}

/// Вызов свойств и методов по имени.
struct Disp(IDispatch);

impl Disp {
    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: &mut [VARIANT]) -> Result<VARIANT> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut id = 0;
        let mut put = DISPID_PROPERTYPUT;
        let mut out = VARIANT::default();
        args.reverse();
        let mut params =
            DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
        if flags == DISPATCH_PROPERTYPUT {
            params.rgdispidNamedArgs = &mut put;
            params.cNamedArgs = 1;
        }
        unsafe {
            self.0.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0x400, &mut id)?;
            self.0.Invoke(id, &GUID::zeroed(), 0x400, flags, &params, Some(&mut out), None, None)?;
        }
        Ok(out)
    }
    fn put(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, &mut [value.into()]).map(drop)
    }
    fn get(&self, name: &str) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_PROPERTYGET, &mut [])
    }
    fn child(&self, name: &str) -> Result<Disp> {
        IDispatch::try_from(&self.get(name)?).map(Disp)
    }
    fn call(&self, name: &str, args: &mut [VARIANT]) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_METHOD, args)
    }
}

/// Интерфейс без IDispatch: методы вызываются по номеру в таблице.
struct Raw(IUnknown);

impl Raw {
    fn new(from: &IDispatch, iid: &GUID) -> Result<Raw> {
        let mut p = ptr::null_mut();
        unsafe {
            from.query(iid, &mut p).ok()?;
            Ok(Raw(IUnknown::from_raw(p)))
        }
    }
    unsafe fn slot(&self, n: usize) -> *const c_void {
        let table = *(self.0.as_raw() as *const *const *const c_void);
        *table.add(n)
    }
    fn put_bool(&self, slot: usize, on: bool) -> Result<()> {
        unsafe {
            let f: extern "system" fn(*mut c_void, VARIANT_BOOL) -> HRESULT = std::mem::transmute(self.slot(slot));
            f(self.0.as_raw(), on.into()).ok()
        }
    }
}

pub struct Options<'a> {
    pub profile: &'a Profile,
    pub password: &'a str,
    pub size: (i32, i32),
    pub dpi: u32,
    pub grab_keys: bool,
    /// Пароль вводит пользователь в окне Windows, сохранённый не передаём.
    pub prompt: bool,
    /// Удалённый стол повторяет расположение всех мониторов, size тогда размер их общей области.
    pub multi: bool,
}

pub struct Control {
    client: Disp,
    /// Окно-контейнер AtlAxWin.
    pub hwnd: HWND,
    /// Невидимый владелец окон Windows с паролем и сертификатом. Без него они блокировали бы
    /// главное окно, а вопрос о сертификате открывался бы за краем экрана, рядом со скрытым столом.
    pub perch: HWND,
    point: IConnectionPoint,
    cookie: u32,
}

/// Масштаб для удалённого стола: проценты и допустимое протоколом значение для устройства.
fn scale(dpi: u32) -> (u32, u32) {
    let percent = (dpi * 100 / 96).clamp(100, 500);
    let device = if percent < 120 { 100 } else if percent < 160 { 140 } else { 180 };
    (percent, device)
}

/// Размер стола, который принимает протокол: от 200 до 8192, ширина чётная.
pub fn fit(w: i32, h: i32) -> (i32, i32) {
    (w.clamp(200, 8192) & !1, h.clamp(200, 8192))
}

impl Control {
    pub fn new(host: HWND, main: HWND, size: (i32, i32), on: Box<dyn Fn(Event)>) -> Result<Control> {
        type Attach = unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT;
        unsafe {
            let atl = LoadLibraryW(w!("atl.dll"))?;
            let init = GetProcAddress(atl, windows::core::s!("AtlAxWinInit")).ok_or(E_NOINTERFACE)?;
            init();
            let attach = GetProcAddress(atl, windows::core::s!("AtlAxAttachControl")).ok_or(E_NOINTERFACE)?;
            let attach: Attach = std::mem::transmute(attach);

            let object: IDispatch = CoCreateInstance(&CLIENT, None, CLSCTX_INPROC_SERVER)?;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("AtlAxWin"), w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0, 0, size.0, size.1, Some(host), None, None, None,
            )?;
            // Окно с паролем Windows ставит посреди владельца.
            let mut at = RECT::default();
            let _ = GetWindowRect(GetAncestor(host, GA_ROOT), &mut at);
            let perch = CreateWindowExW(
                WS_EX_TOOLWINDOW, w!("Static"), w!(""), WS_POPUP | WS_VISIBLE,
                (at.left + at.right) / 2, (at.top + at.bottom) / 2, 0, 0, Some(main), None, None, None,
            ).inspect_err(|_| drop(DestroyWindow(hwnd)))?;
            let hooked = (|| {
                attach(object.as_raw(), hwnd, ptr::null_mut()).ok()?;
                let sink: IUnknown = Sink(on).into();
                let point = object.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&IMsTscAxEvents::IID)?;
                let cookie = point.Advise(&sink)?;
                Ok((point, cookie))
            })();
            match hooked {
                Ok((point, cookie)) => Ok(Control { client: Disp(object), hwnd, perch, point, cookie }),
                Err(e) => {
                    let _ = DestroyWindow(perch);
                    let _ = DestroyWindow(hwnd);
                    Err(e)
                }
            }
        }
    }

    pub fn connect(&self, o: Options) -> Result<()> {
        let (c, p) = (&self.client, o.profile);
        let (domain, user) = p.login();
        let (w, h) = fit(o.size.0, o.size.1);
        c.put("Server", p.host.as_str())?;
        c.put("UserName", user)?;
        c.put("Domain", domain)?;
        c.put("DesktopWidth", w)?;
        c.put("DesktopHeight", h)?;
        c.put("ColorDepth", if p.slow { 16 } else { 32 })?;

        let a = c.child("AdvancedSettings9")?;
        a.put("RDPPort", p.port as i32)?;
        if !o.password.is_empty() && !o.prompt {
            a.put("ClearTextPassword", o.password)?;
        }
        a.put("EnableCredSspSupport", true)?;
        a.put("NegotiateSecurityLayer", true)?;
        a.put("AuthenticationLevel", match p.verify.as_str() { "never" => 0, "strict" => 1, _ => 2 })?;
        // Переподключением занимаемся сами: у компонента попытки заканчиваются.
        a.put("EnableAutoReconnect", false)?;
        // Обрыв простаивающего сеанса компонент всё равно не замечает: за этим следит Session::guard.
        a.put("keepAliveInterval", 10_000)?;
        a.put("SmartSizing", true)?;
        a.put("GrabFocusOnConnect", false)?;
        a.put("ContainerHandledFullScreen", 1)?;
        a.put("EnableWindowsKey", 1)?;
        a.put("RedirectClipboard", p.clipboard)?;
        // Звук, диски и принтеры заняли бы весь медленный канал.
        a.put("RedirectDrives", p.drives && !p.slow)?;
        a.put("RedirectPrinters", p.printers && !p.slow)?;
        a.put("AudioRedirectionMode", match p.audio.as_str() { "remote" => 1, "local" if !p.slow => 0, _ => 2 })?;
        a.put("ConnectToAdministerServer", p.admin)?;
        if p.slow {
            // Замеры скорости сами съедают канал, поэтому сразу говорим серверу: модем.
            a.put("BandwidthDetection", false)?;
            a.put("NetworkConnectionType", 1)?;
            // Без обоев, содержимого окон при перетаскивании, анимации, тем, тени и мигания курсора.
            a.put("PerformanceFlags", 0x01 | 0x02 | 0x04 | 0x08 | 0x20 | 0x40)?;
            a.put("Compress", 1)?;
            a.put("BitmapPersistence", 1)?;
            a.put("RedirectSmartCards", false)?;
            a.put("overallConnectionTimeout", 600)?;
            a.put("singleConnectionTimeout", 600)?;
        } else {
            a.put("BandwidthDetection", true)?;
            a.put("NetworkConnectionType", 7)?;
            a.put("PerformanceFlags", 0x80 | 0x100)?;
        }
        // Необязательное: ошибка здесь не мешает подключиться.
        if let Ok(s) = c.child("SecuredSettings3") {
            let _ = s.put("KeyboardHookMode", if o.grab_keys { 1 } else { 0 });
        }

        let t = c.child("TransportSettings4")?;
        if p.gateway.is_empty() {
            t.put("GatewayUsageMethod", 0)?;
        } else {
            t.put("GatewayHostname", p.gateway.as_str())?;
            t.put("GatewayUsageMethod", 1)?;
            t.put("GatewayProfileUsageMethod", 1)?;
            t.put("GatewayCredsSource", 0)?;
            t.put("GatewayUsername", user)?;
            t.put("GatewayDomain", domain)?;
            if !o.password.is_empty() && !o.prompt {
                t.put("GatewayPassword", o.password)?;
            }
        }

        // Пароль спрашивает наше окно, системное только мешало бы переподключению.
        // Исключение: сервер с политикой «всегда запрашивать пароль» верит только системному.
        let raw = Raw::new(&c.0, &NON_SCRIPTABLE5)?;
        let ask = o.prompt || o.password.is_empty();
        if o.multi {
            c.put("FullScreen", true)?;
            raw.put_bool(53, true)?; // UseMultimon
        }
        raw.put_bool(19, o.prompt)?; // PromptForCredentials
        raw.put_bool(47, false)?; // PromptForCredsOnClient
        raw.put_bool(63, ask)?; // AllowPromptingForCredentials
        if o.prompt {
            raw.put_bool(45, false)?; // AllowCredentialSaving: этот сервер сохранённое всё равно не примет
        }
        // UIParentWindowHandle: окна Windows открываются поверх нашего, а не где-то сзади.
        unsafe {
            let f: extern "system" fn(*mut c_void, HWND) -> HRESULT = std::mem::transmute(raw.slot(15));
            f(raw.0.as_raw(), self.perch).ok()?;
        }

        let (percent, device) = scale(o.dpi);
        let _ = self.extended("DesktopScaleFactor", percent);
        let _ = self.extended("DeviceScaleFactor", device);
        if p.slow {
            let _ = self.extended("DisableUDPTransport", true);
        }
        c.call("Connect", &mut []).map(drop)
    }

    fn extended(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        let raw = Raw::new(&self.client.0, &EXTENDED)?;
        let value = value.into();
        unsafe {
            let f: extern "system" fn(*mut c_void, ManuallyDrop<BSTR>, *const VARIANT) -> HRESULT =
                std::mem::transmute(raw.slot(3));
            let mut name = ManuallyDrop::new(BSTR::from(name));
            let r = f(raw.0.as_raw(), std::mem::transmute_copy(&name), &value).ok();
            ManuallyDrop::drop(&mut name);
            r
        }
    }

    pub fn disconnect(&self) {
        let _ = self.client.call("Disconnect", &mut []);
    }

    /// Меняет разрешение стола без переподключения. Старые серверы этого не умеют.
    pub fn resize(&self, w: i32, h: i32, dpi: u32) -> Result<()> {
        let (w, h) = fit(w, h);
        let (percent, device) = scale(dpi);
        let mm = |px: i32| (px as u32 * 254 / dpi.max(1) / 10).clamp(10, 10_000);
        let mut args =
            [w as u32, h as u32, mm(w), mm(h), 0, percent, device].map(VARIANT::from);
        self.client.call("UpdateSessionDisplaySettings", &mut args).map(drop)
    }

    pub fn extended_reason(&self) -> i32 {
        self.client.get("ExtendedDisconnectReason").ok().and_then(|v| i32::try_from(&v).ok()).unwrap_or(0)
    }

    pub fn describe(&self, code: i32, ext: i32) -> String {
        let mut args = [VARIANT::from(code as u32), VARIANT::from(ext as u32)];
        let text = self.client.call("GetErrorDescription", &mut args).ok();
        let text = text.map_or(String::new(), |v| unsafe {
            let inner = &v.Anonymous.Anonymous;
            if inner.vt == VT_BSTR { inner.Anonymous.bstrVal.to_string() } else { String::new() }
        });
        // Система разбивает текст на строки и дополняет советами, хватает первого абзаца.
        text.split("\r\n\r\n").next().unwrap_or("").replace("\r\n", " ").trim().to_string()
    }

    pub fn send_ctrl_alt_del(&self) -> Result<()> {
        let raw = Raw::new(&self.client.0, &NON_SCRIPTABLE)?;
        let keys = [0x1d, 0x38, 0x153, 0x153, 0x38, 0x1d];
        let up = [false, false, false, true, true, true].map(VARIANT_BOOL::from);
        unsafe {
            let f: extern "system" fn(*mut c_void, i32, *const VARIANT_BOOL, *const i32) -> HRESULT =
                std::mem::transmute(raw.slot(14));
            f(raw.0.as_raw(), keys.len() as i32, up.as_ptr(), keys.as_ptr()).ok()
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        unsafe {
            let _ = self.point.Unadvise(self.cookie);
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.perch);
        }
    }
}
