//! Safe wrappers around the Win32 APIs of the tray app, the main window and
//! the updater (WinHTTP, CNG hashing), and what an executable is (version
//! resource, signature).
//!
//! Together with [`crate::process`] this tree is the only place allowed to
//! contain `unsafe` (spec Q4 as widened in WP7). Each module wraps one
//! concern and exposes safe functions only; all decisions (what the menu
//! shows, which icon, what a click does) are made by safe code in
//! [`crate::tray`].

pub mod console;
pub mod dialog;
pub mod etw;
pub mod fileinfo;
pub mod hash;
pub mod http;
pub mod icon;
pub mod instance;
pub mod net;
pub mod pipe;
pub mod registry;
pub mod service;
pub mod shortcut;
pub mod sources;
pub mod tray;
pub mod webview;

/// UTF-16, NUL-terminated, for `PCWSTR` arguments.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A path as UTF-16, NUL-terminated, without loss: names that are not
/// valid Unicode (unpaired surrogates) stay as they are.
fn wide_path(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
