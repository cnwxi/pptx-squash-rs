use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/frame.m");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "macos" {
        return;
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("Unsupported macOS architecture"),
    };
    let obj = dir.join("frame.o");
    assert!(
        Command::new("clang")
            .args([
                "-arch",
                arch,
                "-Oz",
                "-fobjc-arc",
                "-c",
                "src/frame.m",
                "-o"
            ])
            .arg(&obj)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("ar")
            .arg("rcs")
            .arg(dir.join("libframe.a"))
            .arg(obj)
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=frame");
    println!("cargo:rustc-link-lib=objc");
    for framework in [
        "Foundation",
        "CoreFoundation",
        "AVFoundation",
        "CoreMedia",
        "CoreGraphics",
        "ImageIO",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
