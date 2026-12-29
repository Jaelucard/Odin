use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../evidence/mac/2b205c4/icon05.png");
    let png = include_bytes!("../evidence/mac/2b205c4/icon05.png");
    assert_eq!(&png[16..24], &[0, 0, 0, 128, 0, 0, 0, 128]);
    let mut ico = vec![0, 0, 1, 0, 1, 0, 128, 128, 0, 0, 1, 0, 32, 0];
    ico.extend((png.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(png);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("odin.ico"), ico).unwrap();
    fs::write(out.join("odin.rc"), "1 ICON \"odin.ico\"\n").unwrap();
    let result = Command::new("rc.exe")
        .current_dir(&out)
        .args(["/nologo", "/fo", "odin.res", "odin.rc"])
        .status()
        .expect("Windows SDK resource compiler");
    assert!(result.success(), "Odin icon could not be embedded");
    println!(
        "cargo:rustc-link-arg-bins={}",
        out.join("odin.res").display()
    );
    println!("cargo:rustc-link-arg-bins=/EXPORT:NvOptimusEnablement,DATA");
    println!("cargo:rustc-link-arg-bins=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
}
