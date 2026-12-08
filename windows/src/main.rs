//! WA Blur untuk Windows: overlay blur privasi di atas WhatsApp Desktop.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
mod geom;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod scan;
#[cfg(windows)]
mod settings;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("WA Blur versi ini hanya untuk Windows. Untuk macOS, pakai build.sh di folder induk.");
}
