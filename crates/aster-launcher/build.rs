// SPDX-License-Identifier: MIT OR Apache-2.0

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // tauri-build embeds the Windows resource file (icon + version info)
        // and our custom asInvoker manifest: the launcher/UI/supervisor run
        // as the logged-in user (no UAC at launch); only the separate
        // `aoostar-helper` service is privileged. The manifest MUST also keep
        // the Common-Controls v6 dependency: Tauri's default manifest has it
        // and muda/tray-icon imports TaskDialogIndirect, which only exists in
        // ComCtl32 v6.
        // One resource file only: no duplicate manifests or icons from a
        // second winresource pass.
        let attributes = tauri_build::Attributes::new().windows_attributes(
            tauri_build::WindowsAttributes::new()
                .window_icon_path("aster-launcher.ico")
                .app_manifest(include_str!("aster-launcher.manifest")),
        );
        tauri_build::try_build(attributes)
            .expect("failed to embed Windows manifest/icon into aster-launcher.exe");
    } else {
        tauri_build::build();
    }
}
