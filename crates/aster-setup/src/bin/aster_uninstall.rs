// SPDX-License-Identifier: MIT OR Apache-2.0

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        std::process::exit(aster_setup::gui::run_uninstall());
    }
    #[cfg(not(windows))]
    {
        eprintln!(
            "aster-uninstall: the AOOSTAR LCD Windows uninstaller GUI is only supported on Windows."
        );
        std::process::exit(2);
    }
}
