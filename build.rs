use std::{env, path::PathBuf, process::Command};

fn main() {
    const SHADER: &str = "shaders/raymarcher.comp.slang";

    println!("cargo:rerun-if-changed=shaders");
    println!("cargo:rerun-if-env-changed=SLANGC");
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");

    let executable = format!("slangc{}", env::consts::EXE_SUFFIX);
    let compiler = env::var_os("SLANGC")
        .map(PathBuf::from)
        .or_else(|| {
            let sdk = PathBuf::from(env::var_os("VULKAN_SDK")?);
            let path = sdk.join("bin").join(&executable);
            path.is_file().then_some(path)
        })
        .unwrap_or_else(|| PathBuf::from(executable));
    let output =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("raymarcher.spv");

    let status = Command::new(&compiler)
        .arg(SHADER)
        .args([
            "-target",
            "spirv",
            "-profile",
            "spirv_1_6",
            "-capability",
            "spvImageGatherExtended",
            "-fvk-use-scalar-layout",
            "-matrix-layout-column-major",
            "-fvk-use-entrypoint-name",
            "-Ishaders",
            "-o",
        ])
        .arg(output)
        .status()
        .unwrap_or_else(|error| {
            panic!(
                "Could not run {} ({error}). Install slangc or set SLANGC to its path.",
                compiler.display()
            )
        });

    assert!(
        status.success(),
        "Slang failed to compile {SHADER} ({status})"
    );
}
