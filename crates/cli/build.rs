use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let models_dir = workspace_root.join("models");
    let out_file =
        PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("bundled_model.rs");
    let bundle_enabled = env::var_os("CARGO_FEATURE_BUNDLE_MODEL").is_some();

    println!("cargo:rerun-if-changed={}", models_dir.display());

    let model_path = if bundle_enabled {
        find_first_gguf(&models_dir)
    } else {
        None
    };
    if let Some(path) = model_path.as_ref() {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    let generated = match model_path {
        Some(path) => {
            let name = path
                .file_name()
                .expect("model file name")
                .to_string_lossy()
                .into_owned();
            format!(
                "pub const BUNDLED_MODEL_NAME: Option<&str> = Some({name:?});\n\
                 pub const BUNDLED_MODEL_BYTES: Option<&[u8]> = Some(include_bytes!({path:?}));\n"
            )
        }
        None => {
            if bundle_enabled {
                println!(
                    "cargo:warning=feature `bundle-model` enabled but no .gguf found under {}",
                    models_dir.display()
                );
            }
            "pub const BUNDLED_MODEL_NAME: Option<&str> = None;\n\
             pub const BUNDLED_MODEL_BYTES: Option<&[u8]> = None;\n"
                .to_owned()
        }
    };

    fs::write(&out_file, generated).expect("write bundled model metadata");
}

fn find_first_gguf(models_dir: &Path) -> Option<PathBuf> {
    let mut files = fs::read_dir(models_dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gguf")))
        .collect::<Vec<_>>();
    files.sort();
    files.into_iter().next()
}
