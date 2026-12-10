use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

const SHADER: &str = "shaders/pixel-art.comp.slang";

fn main() {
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
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let reflection = out_dir.join("main.json");
    let status = Command::new(&compiler)
        .arg(SHADER)
        .args([
            "-entry",
            "main",
            "-target",
            "spirv",
            "-profile",
            "spirv_1_6",
            "-fvk-use-scalar-layout",
            "-matrix-layout-column-major",
            "-fvk-use-entrypoint-name",
            "-Ishaders",
            "-reflection-json",
        ])
        .arg(&reflection)
        .arg("-o")
        .arg(out_dir.join("main.spv"))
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
    write_shader_layout(&reflection, &out_dir.join("shader_layout.rs"));
}

fn write_shader_layout(reflection: &Path, output: &Path) {
    let layout: Value = serde_json::from_reader(fs::File::open(reflection).unwrap())
        .expect("Read Slang reflection");
    let parameters = layout["parameters"].as_array().expect("Shader parameters");
    let parameter = |name: &str| {
        parameters
            .iter()
            .find(|value| value["name"] == name)
            .unwrap_or_else(|| panic!("Missing shader parameter {name}"))
    };
    let mut rust = String::new();
    for (constant, name) in [
        ("OUTPUT_BINDING", "result"),
        ("FRAME_BINDING", "frame"),
        ("TEXTURE_BINDING", "scene_textures"),
        ("SAMPLER_BINDING", "relief_sampler"),
        ("STATS_BINDING", "render_stats"),
    ] {
        let binding = &parameter(name)["binding"];
        assert_eq!(binding["space"].as_u64().unwrap_or(0), 0);
        let index = binding["index"].as_u64().expect("Shader binding index");
        rust.push_str(&format!("const {constant}: u32 = {index};\n"));
    }
    let capacity = parameter("scene_textures")["type"]["elementCount"]
        .as_u64()
        .expect("Fixed-size texture array");
    let group = &layout["entryPoints"][0]["threadGroupSize"];
    let x = group[0].as_u64().expect("Workgroup width");
    let y = group[1].as_u64().expect("Workgroup height");
    assert_eq!(group[2].as_u64(), Some(1));
    rust.push_str(&format!(
        "const TEXTURE_CAPACITY: u32 = {capacity};\nconst WORKGROUP: [u32; 2] = [{x}, {y}];\n"
    ));
    fs::write(output, rust).expect("Write shader binding constants");
}
