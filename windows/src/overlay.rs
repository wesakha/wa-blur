//! Jendela overlay tembus-klik yang mem-blur isi di belakangnya.
//!
//! Blur memakai SetWindowCompositionAttribute (accent blur-behind milik DWM). Lubang-lubang
//! (bagian yang dibuka saat hover) dibuat dengan window region, jadi DWM tidak menggambar
//! blur di sana.

use crate::geom::R;
use crate::settings::{RenderMode, Strength};
use std::ffi::c_void;
use windows::core::{s, w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient: u32,
    anim: u32,
}

#[repr(C)]
struct CompAttrData {
    attr: u32,
    data: *mut c_void,
    size: usize,
}

type SwcaFn = unsafe extern "system" fn(HWND, *mut CompAttrData) -> i32;

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

pub type Shape = Vec<(R, Vec<R>)>;

pub struct Overlay {
    pub hwnd: HWND,
    mode: RenderMode,
    pos: R,
    surface: (i32, i32),
    shape: Option<Shape>,
    shown: bool,
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub fn register_class(hinst: HINSTANCE) {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: w!("WABlurOverlay"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
}

impl Overlay {
    pub fn new(hinst: HINSTANCE, mode: RenderMode, strength: Strength) -> Result<Overlay> {
        unsafe {
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(
                ex,
                w!("WABlurOverlay"),
                w!("WA Blur Overlay"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst),
                None,
            )?;
            if mode == RenderMode::A {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
            }
            // Jangan ikut tertangkap animasi/peek DWM.
            let on: i32 = 1;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_EXCLUDED_FROM_PEEK, &on as *const i32 as *const c_void, 4);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const i32 as *const c_void, 4);
            let mut o = Overlay { hwnd, mode, pos: R::default(), surface: (0, 0), shape: None, shown: false };
            o.set_strength(strength);
            o.set_shape(vec![]);
            Ok(o)
        }
    }

    pub fn set_strength(&mut self, strength: Strength) {
        unsafe {
            let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return };
            let Some(p) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return };
            let f: SwcaFn = std::mem::transmute(p);
            let mut ap = match strength {
                Strength::Halus => AccentPolicy { state: ACCENT_ENABLE_BLURBEHIND, flags: 0, gradient: 0, anim: 0 },
                // Warna gradien AABBGGRR dengan alpha 1: hampir tanpa tint.
                Strength::Kuat => {
                    AccentPolicy { state: ACCENT_ENABLE_ACRYLICBLURBEHIND, flags: 2, gradient: 0x0100_0000, anim: 0 }
                }
            };
            let mut d = CompAttrData {
                attr: WCA_ACCENT_POLICY,
                data: &mut ap as *mut AccentPolicy as *mut c_void,
                size: std::mem::size_of::<AccentPolicy>(),
            };
            f(self.hwnd, &mut d);
        }
    }

    /// Mode B: permukaan layered per-piksel dengan alpha 1 (tak terlihat, tapi DWM tetap
    /// menggambar blur di belakangnya).
    fn update_surface(&mut self, w: i32, h: i32) {
        if self.mode != RenderMode::B || self.surface == (w, h) || w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                px.fill(0x0100_0000);
                let old = SelectObject(mem, bmp.into());
                let size = SIZE { cx: w, cy: h };
                let src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    Some(screen),
                    None,
                    Some(&size),
                    Some(mem),
                    Some(&src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                SelectObject(mem, old);
                let _ = DeleteObject(bmp.into());
            }
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
        }
        self.surface = (w, h);
    }

    /// Letakkan overlay persis di atas jendela WhatsApp dalam urutan-z.
    pub fn place(&mut self, target: HWND, rect: R) {
        unsafe {
            let prev = GetWindow(target, GW_HWNDPREV).unwrap_or_default();
            let moved = rect != self.pos;
            if moved {
                self.update_surface(rect.w(), rect.h());
            }
            let flags = SWP_NOACTIVATE | if self.shown { SWP_NOOWNERZORDER } else { SWP_SHOWWINDOW };
            if prev != self.hwnd {
                let after = if prev.is_invalid() { HWND_TOP } else { prev };
                let _ = SetWindowPos(self.hwnd, Some(after), rect.l, rect.t, rect.w(), rect.h(), flags);
            } else if moved || !self.shown {
                let _ = SetWindowPos(self.hwnd, None, rect.l, rect.t, rect.w(), rect.h(), flags | SWP_NOZORDER);
            }
            self.pos = rect;
            self.shown = true;
        }
    }

    pub fn hide(&mut self) {
        if self.shown {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.shown = false;
        }
    }

    /// Bentuk overlay: gabungan area blur, masing-masing dikurangi lubang bersudut bulat.
    pub fn set_shape(&mut self, shape: Shape) {
        if self.shape.as_ref() == Some(&shape) {
            return;
        }
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            for (rect, holes) in &shape {
                let a = CreateRectRgn(rect.l, rect.t, rect.r, rect.b);
                for h in holes {
                    let d = (h.h() / 2).min(20).max(1);
                    let hr = CreateRoundRectRgn(h.l, h.t, h.r + 1, h.b + 1, d * 2, d * 2);
                    CombineRgn(Some(a), Some(a), Some(hr), RGN_DIFF);
                    let _ = DeleteObject(hr.into());
                }
                CombineRgn(Some(rgn), Some(rgn), Some(a), RGN_OR);
                let _ = DeleteObject(a.into());
            }
            // Setelah SetWindowRgn, region dimiliki sistem.
            SetWindowRgn(self.hwnd, Some(rgn), true);
        }
        self.shape = Some(shape);
    }

    pub fn destroy(self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
