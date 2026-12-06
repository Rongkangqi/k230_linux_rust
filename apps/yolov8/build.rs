use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/k230.cc");
    for var in ["K230_CXX", "K230_STAGING", "K230_MMZ_ARCHIVE"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    if env::var_os("CARGO_FEATURE_BOARD").is_none() {
        return;
    }
    assert_eq!(env::var("TARGET").unwrap(), "riscv64gc-unknown-linux-gnu");
    let stage = PathBuf::from(env::var_os("K230_STAGING").expect("set K230_STAGING"));
    let cxx = env::var_os("K230_CXX").expect("set K230_CXX");
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("k230.o");
    let headers = stage.join("usr/include");
    let status = Command::new(cxx)
        .args([
            "-std=c++17",
            "-O2",
            "-fPIC",
            "-mcpu=c908v",
            "-mabi=lp64d",
            "-Wall",
            "-Wextra",
        ])
        .arg("-isystem")
        .arg(&headers)
        .arg("-isystem")
        .arg(headers.join("libdrm"))
        .args(["-c", "native/k230.cc", "-o"])
        .arg(&object)
        .status()
        .expect("start Xuantie C++ compiler");
    assert!(status.success(), "compile K230 C ABI");

    let sdk_libs = stage.join("usr/lib");
    let libs = object.parent().unwrap().join("sdk-libs");
    fs::create_dir_all(&libs).expect("create SDK linker directory");
    for filename in [
        "libNncase.Runtime.Native.a",
        "libnncase.rt_modules.k230.a",
        "libfunctional_k230.a",
        "libv4l2-drm.so",
        "libdisplay.so",
        "libdrm.so",
        "libmmz.a",
    ] {
        let source = if filename == "libmmz.a" {
            env::var_os("K230_MMZ_ARCHIVE")
                .map(PathBuf::from)
                .unwrap_or_else(|| sdk_libs.join(filename))
        } else {
            sdk_libs.join(filename)
        };
        println!("cargo:rerun-if-changed={}", source.display());
        fs::copy(&source, libs.join(filename))
            .unwrap_or_else(|error| panic!("copy {}: {error}", source.display()));
    }
    println!("cargo:rustc-link-arg={}", object.display());
    println!("cargo:rustc-link-arg=-L{}", libs.display());
    println!(
        "cargo:rustc-link-arg=-Wl,-rpath-link,{}",
        sdk_libs.display()
    );
    println!("cargo:rustc-link-arg=-Wl,--start-group");
    for library in [
        "Nncase.Runtime.Native",
        "nncase.rt_modules.k230",
        "functional_k230",
        "v4l2-drm",
        "display",
        "drm",
        "mmz",
        "stdc++",
        "pthread",
        "m",
        "dl",
        "c",
    ] {
        println!("cargo:rustc-link-arg=-l{library}");
    }
    println!("cargo:rustc-link-arg=-Wl,--end-group");
}
