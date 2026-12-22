//! Compile llama.cpp, libmtmd et l'API `vl_*` / `vr_*` d'Alfred. Mac : un objet statique qui n'exporte que ces symboles. Windows x64 :
//! `vl-vulkan.dll` et `vl-cpu.dll`. Ailleurs : rien, la compréhension des images en local est indisponible
//! (`available()` rend faux).

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=CMakeLists.txt");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=vl");
    println!("cargo:rustc-check-cfg=cfg(llamavl)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match (os.as_str(), arch.as_str()) {
        ("macos", _) => macos(&arch),
        ("windows", "x86_64") => windows(),
        _ => return,
    }
    println!("cargo:rustc-cfg=llamavl");
}

fn config(out: &Path) -> cmake::Config {
    let mut config = cmake::Config::new(".");
    config
        .out_dir(out)
        .profile("Release")
        // Variables communes de ggml : sans cela elles resteraient visibles après `ld -r`.
        .cflag(if cfg!(windows) { "" } else { "-fno-common" })
        .cxxflag(if cfg!(windows) { "" } else { "-fno-common" })
        .define("GGML_NATIVE", "OFF")
        .define("GGML_OPENMP", "OFF")
        .define("GGML_BLAS", "OFF")
        .define("GGML_ACCELERATE", "OFF")
        .define("GGML_CCACHE", "OFF")
        .build_target("vl");
    config
}

fn macos(arch: &str) {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let metal = arch == "aarch64";
    let on = if metal { "ON" } else { "OFF" };
    let built = config(&out.join("cmake")).define("GGML_METAL", on).define("GGML_METAL_EMBED_LIBRARY", on).build();
    let libs = built.join("build").join("lib");
    let names = ["libvl.a", "libmtmd.a", "libllama.a", "libggml.a", "libggml-cpu.a", "libggml-metal.a", "libggml-base.a"];
    // Un seul objet, où seuls les symboles vl_* et vr_* restent visibles : le ggml de la voix et celui de la dictée
    // restent à part.
    let object = out.join("vl.o");
    let mut ld = Command::new("ld");
    ld.args(["-r", "-arch", if metal { "arm64" } else { "x86_64" }, "-platform_version", "macos", "11.0", "11.0"]);
    ld.args(["-all_load", "-exported_symbol", "_vl_*", "-exported_symbol", "_vr_*"]);
    ld.args(names.iter().map(|name| libs.join(name)).filter(|lib| lib.is_file()));
    // Bibliothèques des dépendances de libmtmd (empreinte SHA-256 des images…).
    ld.arg(built.join("build").join("llama").join("vendor").join("hash").join("libvendor-hash.a"));
    run(ld.arg("-o").arg(&object));
    let archive = out.join("libllamavl.a");
    let _ = std::fs::remove_file(&archive);
    run(Command::new("ar").arg("crs").arg(&archive).arg(&object));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=llamavl");
    println!("cargo:rustc-link-lib=c++");
    println!("cargo:rustc-link-lib=framework=Foundation");
    if metal {
        println!("cargo:rustc-link-lib=framework=Metal");
        println!("cargo:rustc-link-lib=framework=MetalKit");
    }
}

fn windows() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // Chemin court : la compilation des shaders Vulkan dépasse sinon les 260 caractères de Windows.
    let short = out.ancestors().nth(3).unwrap_or(&out).join("vl");
    let libs = out.join("libs");
    std::fs::create_dir_all(&libs).expect("libs");
    // La CI garde les DLL d'un passage à l'autre : ce dossier, s'il est donné.
    println!("cargo:rerun-if-env-changed=LLAMAVL_CACHE");
    let kept = std::env::var_os("LLAMAVL_CACHE").map(PathBuf::from);
    for (name, vulkan) in [("cpu", "OFF"), ("vulkan", "ON")] {
        let file = format!("vl-{name}.dll");
        if let Some(dll) = kept.as_ref().map(|dir| dir.join(&file)).filter(|dll| dll.is_file()) {
            std::fs::copy(dll, libs.join(&file)).expect("DLL gardée");
            continue;
        }
        let dir = short.join(&name[..1]);
        let built = config(&dir).generator("Ninja").define("VL_DLL", "ON").define("GGML_VULKAN", vulkan).build();
        let dll = built.join("build").join("lib").join("vl.dll");
        std::fs::copy(&dll, libs.join(&file)).expect("vl.dll");
        if let Some(dir) = &kept {
            std::fs::create_dir_all(dir).expect("LLAMAVL_CACHE");
            std::fs::copy(&dll, dir.join(&file)).expect("LLAMAVL_CACHE");
        }
    }
    println!("cargo:lib_dir={}", libs.display());
    println!("cargo:rustc-env=LLAMAVL_LIB_DIR={}", libs.display());
}

fn run(command: &mut Command) {
    let status = command.status().unwrap_or_else(|error| panic!("{command:?} : {error}"));
    assert!(status.success(), "{command:?} : {status}");
}
