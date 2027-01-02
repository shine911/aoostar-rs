// SPDX-License-Identifier: MIT OR Apache-2.0

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        std::process::exit(aster_setup::gui::run_setup());
    }
    #[cfg(not(windows))]
    {
        eprintln!(
            "aster-setup: the AOOSTAR LCD Windows installer GUI is only supported on Windows. \
             Use the portable zip on this platform."
        );
        std::process::exit(2);
    }
}
