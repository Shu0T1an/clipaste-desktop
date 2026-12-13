//! Platform abstraction layer (M0 interface contract v1.1).
//!
//! This module only dispatches by target OS and re-exports the shared types,
//! the nine traits and the platform-selected helpers. All OS specific code
//! lives in `windows/`, `macos/` and `linux/`.
//!
//! v1.1 delta: `data_base_dir()` renamed to `data_dir()` (contract §1: one
//! data-directory entry), `window_handle()` moved onto `PanelPlacement`,
//! `migrate_legacy_autostart()` kept platform-internal (startup only,
//! idempotent, never blocks startup), `capabilities()` stays a mod-level
//! function (no tenth trait).

// M0 deliberately exposes the whole contract surface, including trait methods
// and capability variants the current UI does not consume yet (mac/linux
// skeletons, `Autostart::is_enabled`, `Paster::can_paste`, ...). They are part
// of the frozen interface, not dead code to delete.
#![allow(dead_code)]

pub mod hotkey_recovery;
pub mod traits;
pub mod types;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{
    capabilities, fatal_error_dialog, hotkey_candidates_tried, restore_focus,
    set_hotkey_recovery_hook, start_key_watcher, stop_key_watcher,
};
#[cfg(target_os = "windows")]
pub(crate) use windows::migrate_legacy_autostart;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{
    capabilities, fatal_error_dialog, hotkey_candidates_tried, restore_focus,
    set_hotkey_recovery_hook, start_key_watcher, stop_key_watcher,
};
#[cfg(target_os = "macos")]
pub(crate) use macos::migrate_legacy_autostart;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{
    capabilities, fatal_error_dialog, hotkey_candidates_tried, restore_focus,
    set_hotkey_recovery_hook, start_key_watcher, stop_key_watcher,
};
#[cfg(target_os = "linux")]
pub(crate) use linux::migrate_legacy_autostart;

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
compile_error!("Clipaste platform layer implements only windows / macos / linux");
pub use traits::*;
pub use types::*;

// `data_dir()` is the contract's single data-directory entry (used by storage),
// keep the re-export next to the dispatch table.
#[cfg(target_os = "windows")]
pub use windows::data_dir;
#[cfg(target_os = "macos")]
pub use macos::data_dir;
#[cfg(target_os = "linux")]
pub use linux::data_dir;
