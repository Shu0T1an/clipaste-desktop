//! Platform abstraction layer (M0 interface contract v1).
//!
//! This module only dispatches by target OS and re-exports the shared types,
//! the nine traits and the platform-selected helpers. All OS specific code
//! lives in `windows/`, `macos/` and `linux/`.

// M0 deliberately exposes the whole contract surface, including trait methods
// and capability variants the current UI does not consume yet (mac/linux
// skeletons, `Autostart::is_enabled`, `Paster::can_paste`, ...). They are part
// of the frozen interface, not dead code to delete.
#![allow(dead_code)]

pub mod traits;
pub mod types;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{capabilities, data_base_dir, migrate_legacy_autostart, window_handle};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{capabilities, data_base_dir, migrate_legacy_autostart, window_handle};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{capabilities, data_base_dir, migrate_legacy_autostart, window_handle};

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
compile_error!("Clipaste platform layer implements only windows / macos / linux");
pub use traits::*;
pub use types::*;
