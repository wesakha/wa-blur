//! Setelan disimpan di HKCU\Software\WABlur.

use std::ffi::c_void;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

const KEY: PCWSTR = w!("Software\\WABlur");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("WABlur");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    ChatList,
    Messages,
    Header,
    Composer,
}

impl Region {
    pub const ALL: [Region; 4] = [Region::ChatList, Region::Messages, Region::Header, Region::Composer];

    pub fn title(self) -> &'static str {
        match self {
            Region::ChatList => "Daftar chat",
            Region::Messages => "Isi pesan",
            Region::Header => "Header chat (foto & nama)",
            Region::Composer => "Kolom ketik pesan",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Region::ChatList => "region_chatlist",
            Region::Messages => "region_messages",
            Region::Header => "region_header",
            Region::Composer => "region_composer",
        }
    }
    pub fn default_on(self) -> bool {
        self != Region::Composer
    }
}

fn get_u32(name: &str, default: u32) -> u32 {
    let n = HSTRING::from(name);
    let mut v: u32 = 0;
    let mut sz: u32 = 4;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            &n,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut sz),
        )
    };
    if r == ERROR_SUCCESS {
        v
    } else {
        default
    }
}

fn set_u32(name: &str, v: u32) {
    let n = HSTRING::from(name);
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            &n,
            REG_DWORD.0,
            Some(&v as *const u32 as *const c_void),
            4,
        );
    }
}

/// Mode render overlay. Dua cara berbeda untuk mendapatkan blur di atas jendela lain;
/// mana yang jalan paling baik bisa beda antar versi Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderMode {
    A,
    B,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strength {
    Halus,
    Kuat,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub enabled: bool,
    pub hover: bool,
    regions: [bool; 4],
    pub strength: Strength,
    pub mode: RenderMode,
}

impl Settings {
    pub fn load() -> Settings {
        let mut regions = [false; 4];
        for (i, r) in Region::ALL.iter().enumerate() {
            regions[i] = get_u32(r.key(), r.default_on() as u32) != 0;
        }
        Settings {
            enabled: get_u32("enabled", 1) != 0,
            hover: get_u32("hover", 1) != 0,
            regions,
            strength: if get_u32("strength", 0) == 1 { Strength::Kuat } else { Strength::Halus },
            mode: if get_u32("render_mode", 0) == 1 { RenderMode::B } else { RenderMode::A },
        }
    }

    pub fn save(&self) {
        set_u32("enabled", self.enabled as u32);
        set_u32("hover", self.hover as u32);
        for (i, r) in Region::ALL.iter().enumerate() {
            set_u32(r.key(), self.regions[i] as u32);
        }
        set_u32("strength", (self.strength == Strength::Kuat) as u32);
        set_u32("render_mode", (self.mode == RenderMode::B) as u32);
    }

    pub fn is_on(&self, r: Region) -> bool {
        self.regions[Region::ALL.iter().position(|x| *x == r).unwrap()]
    }

    pub fn set(&mut self, r: Region, on: bool) {
        self.regions[Region::ALL.iter().position(|x| *x == r).unwrap()] = on;
    }
}

pub fn autostart_enabled() -> bool {
    let mut sz: u32 = 0;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, Some(&mut sz)) == ERROR_SUCCESS }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let s = format!("\"{}\"", exe.display());
            let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_NAME,
                REG_SZ.0,
                Some(wide.as_ptr() as *const c_void),
                (wide.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
        }
    }
}
