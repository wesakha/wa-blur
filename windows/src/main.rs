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
    eprintln!("This version of WA Blur is Windows-only. For macOS, use build.sh in the parent folder.");
}
