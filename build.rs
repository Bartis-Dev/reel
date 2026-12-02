use std::{env, fs, path::{Path, PathBuf}, process::Command};

#[path = "src/runtime_name.rs"]
mod runtime_name;

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let mpv_dir = root.join("vendor/mpv");
    println!("cargo:rustc-link-search=native={}", mpv_dir.display());
    println!("cargo:rerun-if-changed=vendor/mpv/libmpv-2.dll");
    println!("cargo:rerun-if-changed=vendor/ffmpeg/ffmpeg.exe");
    // reel.exe must start without libmpv-2.dll beside it: runtime.rs loads the DLL first (from the
    // extracted runtime folder), then the delay-load stubs resolve to that module. Tests link it normally.
    println!("cargo:rustc-link-arg-bins=/DELAYLOAD:libmpv-2.dll");
    println!("cargo:rustc-link-arg-bins=delayimp.lib");

    let dll = mpv_dir.join("libmpv-2.dll");
    let ffmpeg = root.join("vendor/ffmpeg/ffmpeg.exe");
    if env::var_os("CARGO_FEATURE_BUNDLE").is_some() {
        for f in [&dll, &ffmpeg] {
            assert!(f.exists(), "feature bundle needs {}, see README", f.display());
        }
        println!("cargo:rustc-env=REEL_MPV_DLL={}", dll.display());
        println!("cargo:rustc-env=REEL_FFMPEG={}", ffmpeg.display());
        let name = runtime_name::runtime_dir_name(&fs::read(&dll).unwrap(), &fs::read(&ffmpeg).unwrap());
        println!("cargo:rustc-env=REEL_RUNTIME_DIR={name}");
    } else {
        // OUT_DIR sits somewhere below target/<profile>/build/; the exe lives in target/<profile>/.
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        let exe_dir = out
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "build"))
            .and_then(|p| p.parent())
            .expect("OUT_DIR below a build/ directory");
        for f in [&dll, &ffmpeg] {
            let name = f.file_name().unwrap();
            if f.exists() {
                fs::copy(f, exe_dir.join(name)).unwrap_or_else(|e| panic!("copy {}: {e}", f.display()));
            } else {
                println!("cargo:warning={} missing, see README", f.display());
            }
        }
    }

    embed_icon(&PathBuf::from(env::var("OUT_DIR").unwrap()));
}

/// Compiles the app icon into the exe as icon resource 1, which GPUI loads for the window and taskbar.
fn embed_icon(out: &Path) {
    println!("cargo:rerun-if-changed=assets/reel.ico");
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe (Windows SDK) not found, building without an app icon");
        return;
    };
    let ico = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/reel.ico");
    let script = out.join("reel.rc");
    let res = out.join("reel.res");
    fs::write(&script, format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "/"))).expect("write reel.rc");
    let ok = Command::new(rc).arg("/nologo").arg("/fo").arg(&res).arg(&script).status().is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        println!("cargo:warning=rc.exe failed, building without an app icon");
    }
}

/// Newest Windows SDK rc.exe for x64.
fn find_rc() -> Option<PathBuf> {
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(sdk)
        .ok()?
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.exists())
        .collect();
    versions.sort();
    versions.pop()
}
