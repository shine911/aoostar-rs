// SPDX-License-Identifier: MIT OR Apache-2.0

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // tauri-build embeds the Windows resource file (icon + version info)
        // and we pass the existing requireAdministrator manifest so the
        // whole elevated launcher/Tauri process keeps the same privilege
        // model as before. One resource file only: no duplicate manifests or
        // icons from a second winresource pass.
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
