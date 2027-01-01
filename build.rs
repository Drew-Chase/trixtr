use chrono::Timelike;
use std::fs;
use walkdir::WalkDir;

fn main() {
    for entry in WalkDir::new("src") {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            println!("cargo:rerun-if-changed={}", entry.path().display());
        }
    }
    fs::create_dir_all("target/dev-env").expect("failed to create target directory");
    fs::create_dir_all("target/wwwroot").expect("failed to create wwwroot directory");
    // One went out without its interface once
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    assert!(
        !release || fs::exists("target/wwwroot/index.html").unwrap_or(false),
        "build the interface first: pnpm run build:frontend"
    );
    // The built interface is embedded, so a new one needs a new executable
    println!("cargo:rerun-if-changed=target/wwwroot");
    generate_build_number();
    // The ONNX Runtime asks for DirectML.dll, though panels are found on the
    // processor. Loaded only on use, Trixtr also starts where it is missing.
    let target = |k: &str| std::env::var(format!("CARGO_CFG_TARGET_{k}")).unwrap_or_default();
    if target("OS") == "windows" && target("ENV") == "msvc" {
        println!("cargo:rustc-link-arg=/DELAYLOAD:DirectML.dll");
        println!("cargo:rustc-link-arg=delayimp.lib");
    }
    println!("cargo:rerun-if-changed=packaging/icons/icon.ico");
    println!("cargo:rerun-if-env-changed=TRIXTR_TEST_RELEASES");
    if target("OS") == "windows" && cfg!(windows) {
        winresource::WindowsResource::new()
            .set_icon("packaging/icons/icon.ico")
            .set("ProductName", "Trixtr")
            .set("FileDescription", "Trixtr")
            .compile()
            .expect("failed to add the icon");
    }
}

fn generate_build_number() {
    let seconds_past_in_day = chrono::Local::now().num_seconds_from_midnight();
    let build = chrono::Local::now().format("%Y%m%d").to_string();
    let build = format!("{}.{:06}", build, seconds_past_in_day);
    println!("cargo:rustc-env=BUILD={build}");
}
