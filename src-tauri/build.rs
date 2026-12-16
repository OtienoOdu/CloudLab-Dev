fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    tauri_build::build();
    // Ensure Windows unit/integration test binaries inherit Tauri's ComCtl32 v6 manifest
    // so `rfd` / `tauri-plugin-dialog` (`TaskDialogIndirect`) resolves cleanly under `cargo test`.
    #[cfg(target_os = "windows")]
    if let Ok(out_dir) = std::env::var("OUT_DIR") {
        let dir = std::path::Path::new(&out_dir);
        for candidate in ["libresource.a", "resource.lib"] {
            let p = dir.join(candidate);
            if p.exists() {
                println!("cargo:rustc-link-arg-tests={}", p.display());
                break;
            }
        }
    }
}
