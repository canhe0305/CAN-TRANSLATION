fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/icon.icns");
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/macos_audio.m");
        println!("cargo:rerun-if-changed=src/macos_screen_ocr.m");
        println!("cargo:rerun-if-changed=src/macos_window.m");
        cc::Build::new()
            .file("src/macos_audio.m")
            .file("src/macos_screen_ocr.m")
            .file("src/macos_window.m")
            .flag("-fobjc-arc")
            .compile("can_translate_macos_native");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
        println!("cargo:rustc-link-lib=framework=CoreMedia");
        println!("cargo:rustc-link-lib=framework=CoreAudio");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
        println!("cargo:rustc-link-lib=framework=Vision");
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");

        // Objective-C @available(...) emits calls to ___isPlatformVersionAtLeast when
        // MACOSX_DEPLOYMENT_TARGET (10.15) is older than the guarded SDK API (12.3 / 14.0).
        // rustc links with -nodefaultlibs, so clang's runtime archive must be linked explicitly.
        let compiler = cc::Build::new().get_compiler();
        if let Ok(output) = compiler.to_command().arg("--print-resource-dir").output() {
            if output.status.success() {
                let resource_dir = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let darwin_rt_dir = std::path::PathBuf::from(resource_dir)
                    .join("lib")
                    .join("darwin");
                if darwin_rt_dir.join("libclang_rt.osx.a").exists() {
                    println!("cargo:rustc-link-search=native={}", darwin_rt_dir.display());
                    println!("cargo:rustc-link-lib=static=clang_rt.osx");
                }
            }
        }
    }
    tauri_build::build()
}
