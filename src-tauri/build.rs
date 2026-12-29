use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(duet_translation)");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_swift_bridges();
    }
    tauri_build::build()
}

fn build_swift_bridges() {
    println!("cargo:rerun-if-changed=macos/TranslationBridge.swift");
    println!("cargo:rerun-if-changed=macos/PinlandBridge.swift");
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-version"])
        .output();
    let version = sdk.ok().and_then(|out| {
        String::from_utf8_lossy(&out.stdout)
            .split('.')
            .next()?
            .parse::<u32>()
            .ok()
    });
    let translation = version.unwrap_or(0) >= 26;
    if !translation {
        println!(
            "cargo:warning=macOS SDK 26+ required for on-device translation. Keeping built-in guides only."
        );
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return,
    };
    let target = format!("{arch}-apple-macosx11.0");
    let compiler = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .unwrap();
    let swiftc = PathBuf::from(String::from_utf8(compiler.stdout).unwrap().trim());
    let runtime = swiftc.parent().unwrap().join("../lib/swift/macosx");
    let built = Command::new("xcrun")
        .args(["--sdk", "macosx", "swiftc"])
        .args([
            "-parse-as-library",
            "-O",
            "-emit-library",
            "-static",
            "-target",
            &target,
            "-module-name",
            "DuetBridges",
            "-module-cache-path",
        ])
        .arg(out.join("swift-cache"))
        .arg("macos/PinlandBridge.swift")
        .args(translation.then_some("macos/TranslationBridge.swift"))
        .arg("-o")
        .arg(out.join("libDuetBridges.a"))
        .status()
        .expect("failed to invoke swiftc");
    assert!(built.success(), "failed to compile macOS bridges");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", runtime.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    // Swift concurrency is loaded via @rpath when targeting older macOS versions.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=DuetBridges");
    if translation {
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
        println!("cargo:rustc-cfg=duet_translation");
    }
}
