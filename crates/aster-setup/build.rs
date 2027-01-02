// SPDX-License-Identifier: MIT OR Apache-2.0

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let payload_out = out_dir.join("payload.zip");
    println!("cargo:rerun-if-env-changed=ASTER_SETUP_PAYLOAD");
    match env::var_os("ASTER_SETUP_PAYLOAD") {
        Some(value) if !value.is_empty() => {
            let payload = PathBuf::from(&value);
            println!("cargo:rerun-if-changed={}", payload.display());
            let bytes = fs::read(&payload).unwrap_or_else(|err| {
                panic!(
                    "ASTER_SETUP_PAYLOAD={} cannot be read: {err}",
                    payload.display()
                )
            });
            fs::write(&payload_out, &bytes).expect("write embedded payload copy");
        }
        _ => {
            // Development builds without ASTER_SETUP_PAYLOAD embed an empty
            // marker; runtime falls back to adjacent payload.zip / dist\.
            fs::write(&payload_out, []).expect("write empty payload marker");
        }
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../aster-launcher/aster-launcher.ico");
        resource.set_manifest(include_str!("aster-setup.manifest"));
        resource.set("ProductName", "AOOSTAR LCD");
        resource.set("FileDescription", "AOOSTAR LCD Setup");
        resource.set("CompanyName", "AOOSTAR contributors");
        resource.set("LegalCopyright", "MIT OR Apache-2.0");
        let version_parts: Vec<&str> = env!("CARGO_PKG_VERSION").split('.').collect();
        let _ = version_parts;
        resource
            .compile()
            .expect("failed to embed Windows manifest/icon/version info into aster-setup");
    }
}
