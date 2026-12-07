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
    }
    tauri_build::build()
}
