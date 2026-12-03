//! Compile qwentts.cpp. Mac : un objet statique qui n'exporte que `qt_*`. Windows x64 : `qwen-vulkan.dll` et
//! `qwen-cpu.dll`. Ailleurs : rien, la voix est indisponible (`available()` rend faux).

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=CMakeLists.txt");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=laya");
    println!("cargo:rustc-check-cfg=cfg(qwentts)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match (os.as_str(), arch.as_str()) {
        ("macos", _) => macos(&arch),
        ("windows", "x86_64") => windows(),
        _ => return,
    }
    println!("cargo:rustc-cfg=qwentts");
}

fn config(out: &Path) -> cmake::Config {
    let mut config = cmake::Config::new(".");
    config
        .out_dir(out)
        .profile("Release")
        // Variables communes de ggml : sans cela elles resteraient visibles après `ld -r`.
        .cflag(if cfg!(windows) { "" } else { "-fno-common" })
        .define("GGML_NATIVE", "OFF")
        .define("GGML_OPENMP", "OFF")
        .define("GGML_BLAS", "OFF")
        .define("GGML_ACCELERATE", "OFF")
        .define("GGML_CCACHE", "OFF")
        .build_target("qwen");
    config
}

fn macos(arch: &str) {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let metal = arch == "aarch64";
    let on = if metal { "ON" } else { "OFF" };
    let built = config(&out.join("cmake")).define("GGML_METAL", on).define("GGML_METAL_EMBED_LIBRARY", on).build();
    let libs = built.join("build").join("lib");
    let names = ["libqwen.a", "libggml.a", "libggml-cpu.a", "libggml-metal.a", "libggml-base.a"];
    // Un seul objet, où seuls les symboles qt_* restent visibles.
    let object = out.join("qwen.o");
    let mut ld = Command::new("ld");
    ld.args(["-r", "-arch", if metal { "arm64" } else { "x86_64" }, "-platform_version", "macos", "11.0", "11.0"]);
    ld.args(["-all_load", "-exported_symbol", "_qt_*", "-exported_symbol", "_laya_*", "-exported_symbol", "_e5_*"]);
    ld.args(names.iter().map(|name| libs.join(name)).filter(|lib| lib.is_file()));
    run(ld.arg("-o").arg(&object));
    let archive = out.join("libqwentts.a");
    let _ = std::fs::remove_file(&archive);
    run(Command::new("ar").arg("crs").arg(&archive).arg(&object));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=qwentts");
    println!("cargo:rustc-link-lib=c++");
    println!("cargo:rustc-link-lib=framework=Foundation");
    // `@available` (ggml-metal, ici et dans le moteur de dictée) appelle une fonction de compiler-rt quand l'app vise un
    // macOS plus ancien que celui du build ; rustc ne lie pas cette bibliothèque.
    let clang = Command::new("clang").arg("-print-resource-dir").output().expect("clang");
    let resources = PathBuf::from(String::from_utf8_lossy(&clang.stdout).trim());
    println!("cargo:rustc-link-search=native={}", resources.join("lib").join("darwin").display());
    println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
    if metal {
        println!("cargo:rustc-link-lib=framework=Metal");
        println!("cargo:rustc-link-lib=framework=MetalKit");
    }
}

fn windows() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // Chemin court : la compilation des shaders Vulkan dépasse sinon les 260 caractères de Windows.
    let short = out.ancestors().nth(3).unwrap_or(&out).join("qw");
    let libs = out.join("libs");
    std::fs::create_dir_all(&libs).expect("libs");
    // La CI garde les DLL d'un passage à l'autre (la compilation prend une demi-heure) : ce dossier, s'il est donné.
    println!("cargo:rerun-if-env-changed=QWENTTS_CACHE");
    let kept = std::env::var_os("QWENTTS_CACHE").map(PathBuf::from);
    for (name, vulkan) in [("cpu", "OFF"), ("vulkan", "ON")] {
        let file = format!("qwen-{name}.dll");
        if let Some(dll) = kept.as_ref().map(|dir| dir.join(&file)).filter(|dll| dll.is_file()) {
            std::fs::copy(dll, libs.join(&file)).expect("DLL gardée");
            continue;
        }
        let dir = short.join(&name[..1]);
        let built = config(&dir).generator("Ninja").define("QWEN_DLL", "ON").define("GGML_VULKAN", vulkan).build();
        let dll = built.join("build").join("lib").join("qwen.dll");
        std::fs::copy(&dll, libs.join(&file)).expect("qwen.dll");
        if let Some(dir) = &kept {
            std::fs::create_dir_all(dir).expect("QWENTTS_CACHE");
            std::fs::copy(&dll, dir.join(&file)).expect("QWENTTS_CACHE");
        }
    }
    println!("cargo:lib_dir={}", libs.display());
    println!("cargo:rustc-env=QWENTTS_LIB_DIR={}", libs.display());
}

fn run(command: &mut Command) {
    let status = command.status().unwrap_or_else(|error| panic!("{command:?} : {error}"));
    assert!(status.success(), "{command:?} : {status}");
}
