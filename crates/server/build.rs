use std::path::Path;
use std::process::Command;

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let workspace_root = Path::new(&manifest_dir)
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let web_dir = workspace_root.join("web");
    let dist_dir = web_dir.join("dist");

    println!("cargo:rerun-if-changed={}", web_dir.join("src").display());
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("index.html").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("package.json").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("package-lock.json").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("vite.config.ts").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("tsconfig.json").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("tailwind.config.js").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        web_dir.join("postcss.config.js").display()
    );

    if let Some(npm) = find_npm() {
        let status = Command::new(&npm)
            .args(["run", "build"])
            .current_dir(&web_dir)
            .status()
            .unwrap_or_else(|error| {
                panic!(
                    "failed to run `{} run build` for embedded web assets: {error}",
                    npm.display()
                )
            });

        if !status.success() {
            panic!(
                "`{} run build` failed for embedded web assets",
                npm.display()
            );
        }
    } else if !dist_dir.join("index.html").is_file() {
        panic!(
            "embedded web assets are missing: install Node.js/npm or prebuild web/dist before cargo build"
        );
    } else {
        println!(
            "cargo:warning=npm not found, reusing prebuilt embedded web assets from {}",
            dist_dir.display()
        );
    }

    println!("cargo:rerun-if-changed={}", dist_dir.display());
}

fn find_npm() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    let mut candidates = std::env::split_paths(&path)
        .flat_map(|dir| [dir.join("npm"), dir.join("npm.cmd"), dir.join("npm.exe")]);
    candidates.find(|candidate| candidate.is_file())
}
