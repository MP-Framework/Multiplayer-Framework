use std::{env, fs, path::PathBuf};

fn main() {
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=src/rig/direct.c");
        cc::Build::new()
            .file("src/rig/direct.c")
            .compile("sixm_direct");
        println!("cargo:rustc-link-lib=dxguid");
        println!("cargo:rustc-link-lib=ole32");
        println!("cargo:rustc-link-lib=cfgmgr32");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // PengVIn dlopens us RTLD_NOW: a symbol left undefined would fail the
        // load on a player's machine, so fail the link here instead (-z defs).
        // -Bsymbolic: our Win32 stand-ins (platform::win32) bind to ours.
        println!("cargo:rustc-cdylib-link-arg=-Wl,-z,defs");
        println!("cargo:rustc-cdylib-link-arg=-Wl,-Bsymbolic");
    }
    println!("cargo:rerun-if-env-changed=SIXM_NUI_HOST_EXE");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    println!("cargo:rerun-if-env-changed=SIXM_COMPOSITION_DLL");
    let dll = out.join("sixm-nui-composition.dll");
    if let Some(source) = env::var_os("SIXM_COMPOSITION_DLL").map(PathBuf::from) {
        assert!(
            source.is_absolute(),
            "SIXM_COMPOSITION_DLL must be absolute"
        );
        println!("cargo:rerun-if-changed={}", source.display());
        let bytes = fs::read(source).expect("read the locally built composition DLL");
        assert!(
            bytes.starts_with(b"MZ") && bytes.len() > 4096 && bytes.len() <= 48 * 1024 * 1024,
            "invalid composition DLL"
        );
        fs::write(dll, bytes).expect("embed composition DLL");
    } else {
        fs::write(dll, []).expect("write empty composition marker");
    }
    // The free-roam mod: sixm puts it in place when a player picks a mode.
    println!("cargo:rerun-if-env-changed=SIXM_FREEMODE_DLL");
    println!("cargo:rerun-if-env-changed=SIXM_HOST_DLL");
    let host = out.join("sixm_host.dll");
    if let Some(source) = env::var_os("SIXM_HOST_DLL").map(PathBuf::from) {
        assert!(source.is_absolute(), "SIXM_HOST_DLL must be absolute");
        println!("cargo:rerun-if-changed={}", source.display());
        let bytes = fs::read(source).expect("read the pinned MP Framework host");
        assert!(bytes.starts_with(b"MZ") && (4096..=32 * 1024 * 1024).contains(&bytes.len()));
        fs::write(host, bytes).expect("embed MP Framework host");
    } else {
        assert!(env::var_os("CARGO_FEATURE_NUI_RELEASE").is_none(),
            "release requires SIXM_HOST_DLL pointing to the pinned host");
        fs::write(host, []).expect("write empty helper marker");
    }
    let freemode = out.join("larp_freemode.dll");
    if let Some(source) = env::var_os("SIXM_FREEMODE_DLL").map(PathBuf::from) {
        assert!(source.is_absolute(), "SIXM_FREEMODE_DLL must be absolute");
        println!("cargo:rerun-if-changed={}", source.display());
        let bytes = fs::read(source).expect("read the locally built free-roam mod");
        assert!(
            bytes.starts_with(b"MZ") && bytes.len() > 4096 && bytes.len() <= 4 * 1024 * 1024,
            "invalid free-roam mod"
        );
        fs::write(freemode, bytes).expect("embed the free-roam mod");
    } else {
        assert!(
            env::var_os("CARGO_FEATURE_NUI_RELEASE").is_none(),
            "a release requires the compiled free-roam mod; use tools/build_nui.ps1"
        );
        fs::write(freemode, []).expect("write empty free-roam marker");
    }
    let embedded = out.join("sixm-nui-host.exe");
    if let Some(source) = env::var_os("SIXM_NUI_HOST_EXE").map(PathBuf::from) {
        assert!(source.is_absolute(), "SIXM_NUI_HOST_EXE must be absolute");
        println!("cargo:rerun-if-changed={}", source.display());
        let bytes = fs::read(source).expect("read the locally built MP Framework NUI helper");
        assert!(
            bytes.starts_with(b"MZ") && bytes.len() > 4096 && bytes.len() <= 16 * 1024 * 1024,
            "invalid MP Framework NUI helper image"
        );
        fs::write(embedded, bytes).expect("embed MP Framework NUI helper");
    } else {
        assert!(
            env::var_os("CARGO_FEATURE_NUI_RELEASE").is_none(),
            "NUI release requires the compiled helper; use tools/build_nui.ps1"
        );
        fs::write(embedded, []).expect("write empty helper marker");
    }
}
