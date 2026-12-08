//! Loop utama: ikon tray, hotkey, pelacakan jendela WhatsApp, dan penyusunan bentuk blur.

use crate::geom::R;
use crate::overlay::{self, Overlay, Shape};
use crate::scan::{Scanner, Snapshot};
use crate::settings::{self, Region, RenderMode, Settings, Strength};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_KICK: u32 = WM_APP + 2;
const TIMER_TICK: usize = 1;
const HOTKEY_TOGGLE: i32 = 1;

const ID_TOGGLE: u32 = 1;
const ID_REGION: u32 = 10; // 10..13
const ID_HOVER: u32 = 20;
const ID_HALUS: u32 = 30;
const ID_KUAT: u32 = 31;
const ID_MODE_A: u32 = 40;
const ID_MODE_B: u32 = 41;
const ID_LOGIN: u32 = 50;
const ID_DUMP: u32 = 60;
const ID_QUIT: u32 = 99;

static CUR_WA: AtomicIsize = AtomicIsize::new(0);
static MAIN: AtomicIsize = AtomicIsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(true);
static RESCAN: AtomicBool = AtomicBool::new(false);
static KICK_PENDING: AtomicBool = AtomicBool::new(false);
static DUMPING: AtomicBool = AtomicBool::new(false);
static LAST_BUMP: AtomicU64 = AtomicU64::new(0);
static TASKBAR_CREATED: AtomicU64 = AtomicU64::new(0);
static SNAP: Mutex<Option<Arc<Snapshot>>> = Mutex::new(None);

const GUARD_MS: u64 = 250;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

struct App {
    hinst: HINSTANCE,
    main: HWND,
    overlay: Option<Overlay>,
    s: Settings,
    wa: Option<HWND>,
    last_enum: u64,
    wa_pid: HashMap<u32, bool>,
    icon_on: HICON,
    icon_off: HICON,
}

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

fn hwnd_of(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

// ---------- jendela WhatsApp ----------

fn exe_name(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if ok {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

fn is_whatsapp_exe(path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or("").to_lowercase();
    name.contains("whatsapp")
}

fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}

pub fn visible_rect(h: HWND) -> R {
    unsafe {
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            let _ = GetWindowRect(h, &mut r);
        }
        R::new(r.left, r.top, r.right, r.bottom)
    }
}

pub fn dpi_scale(h: HWND) -> f64 {
    let dpi = unsafe { GetDpiForWindow(h) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f64 / 96.0
    }
}

fn is_cloaked(h: HWND) -> bool {
    let mut v: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut u32 as *mut c_void, 4).is_ok() && v != 0
    }
}

unsafe extern "system" fn enum_proc(h: HWND, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<HWND>);
    v.push(h);
    BOOL(1)
}

impl App {
    fn candidate(&mut self, h: HWND) -> bool {
        unsafe {
            if !IsWindowVisible(h).as_bool() || GetWindow(h, GW_OWNER).map_or(false, |o| !o.is_invalid()) {
                return false;
            }
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 {
                return false;
            }
        }
        let pid = window_pid(h);
        if pid == std::process::id() {
            return false;
        }
        *self.wa_pid.entry(pid).or_insert_with(|| is_whatsapp_exe(&exe_name(pid)))
    }

    fn find_wa(&mut self, now: u64) -> Option<HWND> {
        if let Some(h) = self.wa {
            let alive = unsafe { IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() };
            if alive && now.saturating_sub(self.last_enum) < 1500 {
                return Some(h);
            }
        }
        self.last_enum = now;
        let mut all: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut all as *mut Vec<HWND> as isize));
        }
        if self.wa_pid.len() > 512 {
            self.wa_pid.clear();
        }
        let mut best: Option<(HWND, i64)> = None;
        for h in all {
            if !self.candidate(h) {
                continue;
            }
            let r = visible_rect(h);
            let mut area = r.w() as i64 * r.h() as i64;
            if unsafe { IsIconic(h).as_bool() } {
                area = 1;
            }
            if best.map_or(true, |(_, a)| area > a) {
                best = Some((h, area));
            }
        }
        self.wa = best.map(|(h, _)| h);
        self.wa
    }

    fn rebuild_overlay(&mut self) {
        if let Some(o) = self.overlay.take() {
            o.destroy();
        }
        self.overlay = Overlay::new(self.hinst, self.s.mode, self.s.strength).ok();
    }

    fn tick(&mut self) {
        ENABLED.store(self.s.enabled, Relaxed);
        let now = now_ms();
        let wa = self.find_wa(now);
        CUR_WA.store(wa.map_or(0, |h| h.0 as isize), Relaxed);
        let Some(ov) = self.overlay.as_mut() else { return };
        let Some(h) = wa else {
            ov.hide();
            return;
        };
        if !self.s.enabled || unsafe { IsIconic(h).as_bool() } || is_cloaked(h) {
            ov.hide();
            return;
        }
        let vis = visible_rect(h);
        if vis.is_empty() {
            ov.hide();
            return;
        }
        ov.place(h, vis);

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let (mx, my) = (pt.x - vis.l, pt.y - vis.t);
        let scale = dpi_scale(h);
        let snap = SNAP.lock().unwrap().clone();
        let s = &self.s;

        let shape: Shape = match snap {
            Some(sn) if sn.ok && sn.size == (vis.w(), vis.h()) => {
                let bump = LAST_BUMP.load(Relaxed);
                let guarding = now < bump + GUARD_MS || sn.started_ms < bump;
                let mut shape = Vec::new();
                for a in &sn.areas {
                    if !s.is_on(a.region) {
                        continue;
                    }
                    let mut holes = a.fixed.clone();
                    if s.hover
                        && !guarding
                        && a.rect.contains(mx, my)
                        && !a.fixed.iter().any(|f| f.contains(mx, my))
                    {
                        if let Some(hit) = a.items.iter().find(|r| r.contains(mx, my)) {
                            let pad = if a.region == Region::Messages { (6.0 * scale) as i32 } else { 0 };
                            holes.push(hit.inset(-pad, -pad));
                        }
                    }
                    shape.push((a.rect, holes));
                }
                shape
            }
            // Struktur belum terbaca, jendela sedang di-resize, atau tidak dikenali:
            // blur seluruh isi jendela kecuali bilah judul.
            _ => vec![(R::new(0, (32.0 * scale) as i32, vis.w(), vis.h()), vec![])],
        };
        ov.set_shape(shape);
    }

    fn status(&self) -> String {
        if self.wa.is_none() {
            return "Status: WhatsApp tidak ditemukan".into();
        }
        match SNAP.lock().unwrap().as_ref() {
            Some(sn) if sn.ok => format!("Status: OK · {} area · {} ms", sn.areas.len(), sn.ms),
            Some(_) => "Status: struktur WhatsApp tidak dikenali (blur penuh)".into(),
            None => "Status: membaca WhatsApp…".into(),
        }
    }

    fn update_tray(&self, add: bool) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.main,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: if self.s.enabled { self.icon_on } else { self.icon_off },
            ..Default::default()
        };
        let tip = if self.s.enabled { "WA Blur: aktif (Ctrl+Alt+B)" } else { "WA Blur: mati (Ctrl+Alt+B)" };
        for (i, c) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = c;
        }
        unsafe {
            let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
        }
    }

    fn toggle(&mut self) {
        self.s.enabled = !self.s.enabled;
        self.s.save();
        self.update_tray(false);
        self.tick();
    }

    fn show_menu(&mut self) {
        unsafe {
            let m = CreatePopupMenu().unwrap();
            let add = |menu: HMENU, id: u32, text: &str, checked: bool, enabled: bool| {
                let mut f = MF_STRING;
                if checked {
                    f |= MF_CHECKED;
                }
                if !enabled {
                    f |= MF_GRAYED;
                }
                let _ = AppendMenuW(menu, f, id as usize, &HSTRING::from(text));
            };
            let sep = |menu: HMENU| {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            };
            add(m, ID_TOGGLE, "Blur aktif\tCtrl+Alt+B", self.s.enabled, true);
            add(m, 0, &self.status(), false, false);
            sep(m);
            for (i, r) in Region::ALL.iter().enumerate() {
                add(m, ID_REGION + i as u32, r.title(), self.s.is_on(*r), true);
            }
            sep(m);
            add(m, ID_HOVER, "Buka saat kursor di atasnya", self.s.hover, true);
            let sub = CreatePopupMenu().unwrap();
            add(sub, ID_HALUS, "Halus (blur)", self.s.strength == Strength::Halus, true);
            add(sub, ID_KUAT, "Kuat (acrylic)", self.s.strength == Strength::Kuat, true);
            let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Kekuatan blur"));
            let sub2 = CreatePopupMenu().unwrap();
            add(sub2, ID_MODE_A, "Mode A", self.s.mode == RenderMode::A, true);
            add(sub2, ID_MODE_B, "Mode B", self.s.mode == RenderMode::B, true);
            let _ = AppendMenuW(m, MF_POPUP, sub2.0 as usize, w!("Mode render (coba jika blur tidak muncul)"));
            sep(m);
            add(m, ID_LOGIN, "Jalankan saat login", settings::autostart_enabled(), true);
            add(m, ID_DUMP, "Simpan struktur UI WhatsApp (debug)…", false, !DUMPING.load(Relaxed));
            sep(m);
            add(m, ID_QUIT, "Keluar", false, true);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.main);
            let cmd = TrackPopupMenu(
                m,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                None,
                self.main,
                None,
            )
            .0 as u32;
            let _ = PostMessageW(Some(self.main), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            self.command(cmd);
        }
    }

    fn command(&mut self, cmd: u32) {
        match cmd {
            ID_TOGGLE => return self.toggle(),
            c if (ID_REGION..ID_REGION + 4).contains(&c) => {
                let r = Region::ALL[(c - ID_REGION) as usize];
                let on = !self.s.is_on(r);
                self.s.set(r, on);
            }
            ID_HOVER => self.s.hover = !self.s.hover,
            ID_HALUS | ID_KUAT => {
                self.s.strength = if cmd == ID_KUAT { Strength::Kuat } else { Strength::Halus };
                let st = self.s.strength;
                if let Some(o) = self.overlay.as_mut() {
                    o.set_strength(st);
                }
            }
            ID_MODE_A | ID_MODE_B => {
                self.s.mode = if cmd == ID_MODE_B { RenderMode::B } else { RenderMode::A };
                self.rebuild_overlay();
            }
            ID_LOGIN => settings::set_autostart(!settings::autostart_enabled()),
            ID_DUMP => start_dump(),
            ID_QUIT => unsafe {
                DestroyWindow(self.main).ok();
                return;
            },
            _ => return,
        }
        self.s.save();
        self.tick();
    }
}

// ---------- ikon tray ----------

fn make_icon(on: bool) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        };
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let base: u32 = if on { 0x25D366 } else { 0x8A8A8A };
        let n = size as f64;
        let c = n / 2.0;
        for y in 0..size {
            for x in 0..size {
                let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
                let a = (c - 0.5 - d + 0.5).clamp(0.0, 1.0);
                // Dua garis putih, kesan "teks yang di-blur".
                let bar = |cy: f64, len: f64| {
                    let dy = (fy - cy).abs();
                    fx >= c - len && fx <= c + len && dy <= n * 0.07
                };
                let white = bar(n * 0.40, n * 0.24) || bar(n * 0.60, n * 0.16);
                let rgb = if white { 0xFFFFFF } else { base };
                px[(y * size + x) as usize] = ((a * 255.0) as u32) << 24 | rgb;
            }
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let ii = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

// ---------- hook global (scroll/klik/keyboard menunda hover sebentar) ----------

fn bump() {
    LAST_BUMP.store(now_ms(), Relaxed);
    RESCAN.store(true, Relaxed);
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        match wp.0 as u32 {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_LBUTTONDOWN | WM_RBUTTONDOWN => bump(),
            _ => {}
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && (wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN) {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = VIRTUAL_KEY(k.vkCode as u16);
        if matches!(vk, VK_RETURN | VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END)
            && GetForegroundWindow().0 as isize == CUR_WA.load(Relaxed)
        {
            bump();
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_OBJECT_LOCATIONCHANGE
        && (id_object != OBJID_WINDOW.0 || hwnd.0 as isize != CUR_WA.load(Relaxed))
    {
        return;
    }
    if !KICK_PENDING.swap(true, Relaxed) {
        let _ = PostMessageW(Some(hwnd_of(MAIN.load(Relaxed))), WM_KICK, WPARAM(0), LPARAM(0));
    }
}

// ---------- pemindai di thread terpisah ----------

fn scanner_thread() {
    std::thread::spawn(|| {
        let Ok(sc) = Scanner::new() else { return };
        loop {
            let h = CUR_WA.load(Relaxed);
            if h != 0 && ENABLED.load(Relaxed) {
                let hwnd = hwnd_of(h);
                let win = visible_rect(hwnd);
                let started = now_ms();
                let snap = sc.scan(hwnd, win, dpi_scale(hwnd), started);
                *SNAP.lock().unwrap() = Some(Arc::new(snap));
            }
            for _ in 0..8 {
                if RESCAN.swap(false, Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });
}

fn desktop_dir() -> String {
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const c_void));
            if !s.is_empty() {
                return s;
            }
        }
    }
    std::env::var("USERPROFILE").map(|p| format!("{p}\\Desktop")).unwrap_or_else(|_| ".".into())
}

fn message(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("WA Blur"), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

fn start_dump() {
    if DUMPING.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        let h = CUR_WA.load(Relaxed);
        if h == 0 {
            message("WhatsApp tidak ditemukan. Buka WhatsApp, buka satu chat, lalu coba lagi.");
        } else if let Ok(sc) = Scanner::new() {
            let hwnd = hwnd_of(h);
            let exe = exe_name(window_pid(hwnd));
            let text = sc.dump(hwnd, visible_rect(hwnd), dpi_scale(hwnd), &exe);
            let path = format!("{}\\wablur-dump.txt", desktop_dir());
            match std::fs::write(&path, text) {
                Ok(_) => message(&format!(
                    "Struktur UI tersimpan di:\n{path}\n\nFile ini hanya berisi posisi dan jenis elemen, tanpa isi pesan atau nama."
                )),
                Err(e) => message(&format!("Gagal menyimpan {path}: {e}")),
            }
        }
        DUMPING.store(false, Relaxed);
    });
}

// ---------- jendela utama ----------

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        if let Ok(mut g) = a.try_borrow_mut() {
            if let Some(app) = g.as_mut() {
                f(app);
            }
        }
    });
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER_TICK => with_app(|a| a.tick()),
        WM_KICK => {
            KICK_PENDING.store(false, Relaxed);
            with_app(|a| a.tick());
        }
        WM_HOTKEY if wp.0 as i32 == HOTKEY_TOGGLE => with_app(|a| a.toggle()),
        WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                with_app(|a| a.show_menu());
            }
        }
        WM_DESTROY => {
            PostQuitMessage(0);
        }
        m if m as u64 == TASKBAR_CREATED.load(Relaxed) && m != 0 => with_app(|a| a.update_tray(true)),
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(0)
}

pub fn run() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _mutex = CreateMutexW(None, true, w!("Local\\WABlurSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            message("WA Blur sudah berjalan. Cari ikonnya di system tray (pojok kanan bawah).");
            return;
        }

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        overlay::register_class(hinst);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_proc),
            hInstance: hinst,
            lpszClassName: w!("WABlurMain"),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let main = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("WABlurMain"),
            w!("WA Blur"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        )
        .unwrap();
        MAIN.store(main.0 as isize, Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")) as u64, Relaxed);

        let s = Settings::load();
        ENABLED.store(s.enabled, Relaxed);
        let mut app = App {
            hinst,
            main,
            overlay: None,
            s,
            wa: None,
            last_enum: 0,
            wa_pid: HashMap::new(),
            icon_on: make_icon(true),
            icon_off: make_icon(false),
        };
        app.rebuild_overlay();
        app.update_tray(true);
        APP.with(|a| *a.borrow_mut() = Some(app));

        let _ = RegisterHotKey(Some(main), HOTKEY_TOGGLE, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x42);
        let mh = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(hinst), 0).ok();
        let kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), Some(hinst), 0).ok();
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let e1 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(win_event), 0, 0, flags);
        let e2 = SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, None, Some(win_event), 0, 0, flags);
        let e3 = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(win_event),
            0,
            0,
            flags,
        );
        SetTimer(Some(main), TIMER_TICK, 33, None);
        scanner_thread();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        for e in [e1, e2, e3] {
            let _ = UnhookWinEvent(e);
        }
        if let Some(h) = mh {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Some(h) = kh {
            let _ = UnhookWindowsHookEx(h);
        }
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: main,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}
