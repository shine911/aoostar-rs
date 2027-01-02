// SPDX-License-Identifier: MIT OR Apache-2.0

//! AOOSTAR LCD Windows installer/uninstaller library.

#![forbid(non_ascii_idents)]

pub mod fsutil;
pub mod logging;
pub mod manifest;
pub mod paths;
pub mod payload;
pub mod preflight;
pub mod product;

#[cfg(windows)]
pub mod shortcuts;
#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub mod install;

#[cfg(windows)]
pub mod uninstall;

#[cfg(windows)]
pub mod gui;
