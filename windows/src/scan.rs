//! Membaca posisi elemen WhatsApp lewat UI Automation.
//!
//! WhatsApp untuk Windows saat ini memakai WebView2 (WhatsApp Web di dalam jendela app),
//! sehingga pohon UIA-nya berasal dari DOM: atribut `id` muncul sebagai AutomationId
//! (`pane-side`, `main`) dan atribut `role` sebagai AriaRole (`row`, `listitem`, `textbox`).
//! Hanya posisi yang dipakai; teks pesan/nama tidak pernah dibaca.

use crate::geom::R;
use crate::settings::Region;
use std::fmt::Write as _;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;

pub const CT_BUTTON: i32 = 50000;
pub const CT_EDIT: i32 = 50004;
pub const CT_LISTITEM: i32 = 50007;
pub const CT_DATAITEM: i32 = 50029;

#[derive(Clone, Debug)]
pub struct Area {
    pub region: Region,
    /// Relatif terhadap pojok kiri-atas jendela WhatsApp.
    pub rect: R,
    /// Bagian yang dibuka saat kursor berada di atasnya.
    pub items: Vec<R>,
    /// Lubang permanen (misalnya tombol panggilan di header).
    pub fixed: Vec<R>,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Ukuran jendela saat dipindai (piksel fisik).
    pub size: (i32, i32),
    pub areas: Vec<Area>,
    /// `false` jika struktur WhatsApp tidak dikenali; overlay lalu mem-blur seluruh jendela.
    pub ok: bool,
    pub started_ms: u64,
    pub ms: u32,
    pub nodes: usize,
}

pub struct Node {
    pub ct: i32,
    pub aid: String,
    pub class: String,
    pub role: String,
    pub lct: String,
    pub name_len: usize,
    pub rect: R,
    pub kids: Vec<Node>,
}

impl Node {
    fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Node) -> bool) {
        // f mengembalikan false untuk berhenti turun ke anak node ini.
        if f(self) {
            for k in &self.kids {
                k.walk(f);
            }
        }
    }
    fn find_aid(&self, aid: &str) -> Option<&Node> {
        if self.aid == aid {
            return Some(self);
        }
        self.kids.iter().find_map(|k| k.find_aid(aid))
    }
    fn count(&self) -> usize {
        1 + self.kids.iter().map(|k| k.count()).sum::<usize>()
    }
    fn is_row(&self) -> bool {
        self.role == "row" || self.role == "listitem" || self.ct == CT_LISTITEM || self.ct == CT_DATAITEM
    }
    fn is_textbox(&self) -> bool {
        self.role == "textbox" || self.ct == CT_EDIT
    }
}

pub struct Scanner {
    uia: IUIAutomation,
    cr: IUIAutomationCacheRequest,
    cr_dump: IUIAutomationCacheRequest,
}

impl Scanner {
    pub fn new() -> Result<Scanner> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let raw = uia.RawViewCondition()?;
            let make = |extra: bool| -> Result<IUIAutomationCacheRequest> {
                let cr = uia.CreateCacheRequest()?;
                let mut props = vec![
                    UIA_BoundingRectanglePropertyId,
                    UIA_ControlTypePropertyId,
                    UIA_AutomationIdPropertyId,
                    UIA_ClassNamePropertyId,
                    UIA_AriaRolePropertyId,
                ];
                if extra {
                    props.push(UIA_NamePropertyId);
                    props.push(UIA_LocalizedControlTypePropertyId);
                }
                for p in props {
                    cr.AddProperty(p)?;
                }
                cr.SetTreeScope(TreeScope_Subtree)?;
                cr.SetTreeFilter(&raw)?;
                cr.SetAutomationElementMode(AutomationElementMode_None)?;
                Ok(cr)
            };
            let cr = make(false)?;
            let cr_dump = make(true)?;
            Ok(Scanner { uia, cr, cr_dump })
        }
    }

    fn tree(&self, hwnd: HWND, dump: bool) -> Result<Node> {
        unsafe {
            let root = self.uia.ElementFromHandle(hwnd)?;
            let c = root.BuildUpdatedCache(if dump { &self.cr_dump } else { &self.cr })?;
            Ok(conv(&c, dump, 0))
        }
    }

    /// Pindai jendela. `win` = batas jendela yang terlihat (koordinat layar).
    pub fn scan(&self, hwnd: HWND, win: R, scale: f64, started_ms: u64) -> Snapshot {
        let t0 = Instant::now();
        let mut snap = Snapshot { size: (win.w(), win.h()), started_ms, ..Default::default() };
        if let Ok(root) = self.tree(hwnd, false) {
            snap.nodes = root.count();
            let (areas, ok) = analyze(&root, win, scale);
            snap.areas = areas;
            snap.ok = ok;
        }
        snap.ms = t0.elapsed().as_millis() as u32;
        snap
    }

    /// Tulis pohon UIA (tanpa teks) untuk membantu menyetel deteksi.
    pub fn dump(&self, hwnd: HWND, win: R, scale: f64, exe: &str) -> String {
        let mut out = String::new();
        let t0 = Instant::now();
        let root = match self.tree(hwnd, true) {
            Ok(r) => r,
            Err(e) => return format!("Could not read UI Automation: {e}\n"),
        };
        let ms = t0.elapsed().as_millis();
        let _ = writeln!(out, "WA Blur dump");
        let _ = writeln!(out, "exe: {exe}");
        let _ = writeln!(out, "window: {}x{} at ({}, {}), scale {:.2}", win.w(), win.h(), win.l, win.t, scale);
        let _ = writeln!(out, "nodes: {}, read {} ms", root.count(), ms);
        let (areas, ok) = analyze(&root, win, scale);
        let _ = writeln!(out, "detected ok={ok}");
        for a in &areas {
            let _ = writeln!(
                out,
                "  {:?} rect={} items={} fixed={:?}",
                a.region,
                fmt_r(&a.rect),
                a.items.len(),
                a.fixed.iter().map(fmt_r).collect::<Vec<_>>()
            );
            for it in a.items.iter().take(5) {
                let _ = writeln!(out, "      item {}", fmt_r(it));
            }
        }
        let _ = writeln!(out, "\n--- tree (coordinates relative to the window; text is not stored, only its length) ---");
        dump_node(&root, 0, &win, &mut out);
        out
    }
}

unsafe fn conv(e: &IUIAutomationElement, dump: bool, depth: usize) -> Node {
    let rect = e
        .CachedBoundingRectangle()
        .map(|r| R::new(r.left, r.top, r.right, r.bottom))
        .unwrap_or_default();
    let mut n = Node {
        ct: e.CachedControlType().map(|c| c.0).unwrap_or(0),
        aid: e.CachedAutomationId().map(|s| s.display().to_string()).unwrap_or_default(),
        class: e.CachedClassName().map(|s| s.display().to_string()).unwrap_or_default(),
        role: e.CachedAriaRole().map(|s| s.display().to_string()).unwrap_or_default(),
        lct: String::new(),
        name_len: 0,
        rect,
        kids: Vec::new(),
    };
    if dump {
        n.lct = e.CachedLocalizedControlType().map(|s| s.display().to_string()).unwrap_or_default();
        n.name_len = e.CachedName().map(|s| s.len()).unwrap_or(0);
    }
    if depth < 120 {
        if let Ok(arr) = e.GetCachedChildren() {
            let len = arr.Length().unwrap_or(0);
            for i in 0..len {
                if let Ok(k) = arr.GetElement(i) {
                    n.kids.push(conv(&k, dump, depth + 1));
                }
            }
        }
    }
    n
}

fn fmt_r(r: &R) -> String {
    format!("[{},{} {}x{}]", r.l, r.t, r.w(), r.h())
}

fn ct_name(ct: i32) -> &'static str {
    const NAMES: [&str; 41] = [
        "Button", "Calendar", "CheckBox", "ComboBox", "Edit", "Hyperlink", "Image", "ListItem", "List", "Menu",
        "MenuBar", "MenuItem", "ProgressBar", "RadioButton", "ScrollBar", "Slider", "Spinner", "StatusBar", "Tab",
        "TabItem", "Text", "ToolBar", "ToolTip", "Tree", "TreeItem", "Custom", "Group", "Thumb", "DataGrid",
        "DataItem", "Document", "SplitButton", "Window", "Pane", "Header", "HeaderItem", "Table", "TitleBar",
        "Separator", "SemanticZoom", "AppBar",
    ];
    NAMES.get((ct - 50000) as usize).copied().unwrap_or("?")
}

/// Samarkan deretan angka panjang (bisa berisi nomor telepon).
fn mask(s: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for ch in s.chars().chain(std::iter::once('\0')) {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if digits.len() >= 4 {
            out.push('#');
        } else {
            out.push_str(&digits);
        }
        digits.clear();
        if ch != '\0' {
            out.push(ch);
        }
    }
    out
}

fn dump_node(n: &Node, depth: usize, win: &R, out: &mut String) {
    let r = n.rect.offset(-win.l, -win.t);
    let _ = write!(out, "{}{} {}", "  ".repeat(depth.min(60)), ct_name(n.ct), fmt_r(&r));
    if !n.role.is_empty() {
        let _ = write!(out, " role={}", n.role);
    }
    if !n.aid.is_empty() {
        let _ = write!(out, " id={}", mask(&n.aid));
    }
    if !n.class.is_empty() {
        let _ = write!(out, " class={}", mask(&n.class));
    }
    if !n.lct.is_empty() {
        let _ = write!(out, " type={}", n.lct);
    }
    if n.name_len > 0 {
        let _ = write!(out, " name_len={}", n.name_len);
    }
    out.push('\n');
    for k in &n.kids {
        dump_node(k, depth + 1, win, out);
    }
}

/// Ubah pohon UIA menjadi area blur. Mengembalikan (areas, ok).
pub fn analyze(root: &Node, win: R, scale: f64) -> (Vec<Area>, bool) {
    let s = |v: f64| (v * scale).round() as i32;
    let rel = |r: &R| r.inter(&win).offset(-win.l, -win.t);
    let mut areas = Vec::new();

    // Daftar chat: #pane-side (kontainer scroll, di bawah kolom pencarian).
    let pane = root.find_aid("pane-side");
    if let Some(p) = pane {
        let mut items = Vec::new();
        p.walk(&mut |n| {
            let h = n.rect.h();
            if n.is_row() && h >= s(36.0) && h <= s(160.0) && n.rect.w() as f64 >= p.rect.w() as f64 * 0.6 {
                let r = n.rect.inter(&p.rect);
                if !r.is_empty() {
                    items.push(rel(&r));
                }
                return false;
            }
            true
        });
        let rect = rel(&p.rect);
        if !rect.is_empty() {
            areas.push(Area { region: Region::ChatList, rect, items, fixed: vec![] });
        }
    }

    // Percakapan yang sedang dibuka: #main.
    if let Some(m) = root.find_aid("main") {
        let mr = m.rect;
        let mut header: Option<R> = None;
        let mut footer: Option<R> = None;
        let mut textbox: Option<R> = None;
        m.walk(&mut |n| {
            let r = n.rect;
            let wide = r.w() as f64 >= mr.w() as f64 * 0.9;
            if wide && (r.t - mr.t).abs() <= s(3.0) && r.h() >= s(30.0) && r.h() <= s(130.0) {
                if header.map_or(true, |h| r.h() < h.h()) {
                    header = Some(r);
                }
            }
            if textbox.is_none() && n.is_textbox() && r.b > mr.b - s(320.0) && !r.is_empty() {
                textbox = Some(r);
            }
            true
        });
        if let Some(tb) = textbox {
            m.walk(&mut |n| {
                let r = n.rect;
                let wide = r.w() as f64 >= mr.w() as f64 * 0.9;
                if wide && (r.b - mr.b).abs() <= s(3.0) && r.h() <= s(320.0) && r.contains_rect(&tb) {
                    if footer.map_or(true, |f| r.h() < f.h()) {
                        footer = Some(r);
                    }
                }
                true
            });
            if footer.is_none() {
                footer = Some(tb.inset(-s(8.0), -s(8.0)));
            }
        }

        let top = header.map_or(mr.t, |h| h.b);
        let bottom = footer.map_or(mr.b, |f| f.t);
        let msgs = R::new(mr.l, top, mr.r, bottom);

        let mut items = Vec::new();
        m.walk(&mut |n| {
            if n.role == "row" || (n.is_row() && n.role.is_empty()) {
                let row = n.rect;
                if row.inter(&msgs).is_empty() {
                    return false;
                }
                // Gelembung = turunan terbesar yang lebih sempit dari baris tetapi hampir setinggi baris.
                let mut best: Option<R> = None;
                n.walk(&mut |d| {
                    let r = d.rect;
                    if r.w() >= s(20.0)
                        && (r.w() as f64) <= row.w() as f64 * 0.85
                        && (r.h() as f64) >= row.h() as f64 * 0.5
                        && best.map_or(true, |b| r.w() * r.h() > b.w() * b.h())
                    {
                        best = Some(r);
                    }
                    true
                });
                let r = best.unwrap_or(row).inter(&msgs);
                if !r.is_empty() {
                    items.push(rel(&r));
                }
                return false;
            }
            true
        });
        let mrect = rel(&msgs);
        if !mrect.is_empty() {
            areas.push(Area { region: Region::Messages, rect: mrect, items, fixed: vec![] });
        }

        if let Some(h) = header {
            let mid = h.l + h.w() / 2;
            let mut controls = R::default();
            for k in &m.kids {
                k.walk(&mut |n| {
                    if n.ct == CT_BUTTON && n.rect.l > mid && h.contains_rect(&n.rect) {
                        controls = controls.union(&n.rect);
                    }
                    true
                });
            }
            let reveal_r = if controls.is_empty() { h.r } else { controls.l - s(4.0) };
            let reveal = R::new(h.l, h.t, reveal_r, h.b);
            let fixed = if controls.is_empty() { vec![] } else { vec![rel(&controls.inset(-s(6.0), -s(4.0)))] };
            areas.push(Area { region: Region::Header, rect: rel(&h), items: vec![rel(&reveal)], fixed });
        }

        if let Some(f) = footer {
            areas.push(Area { region: Region::Composer, rect: rel(&f), items: vec![], fixed: vec![] });
        }
    }

    (areas, pane.is_some())
}
