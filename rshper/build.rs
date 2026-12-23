use std::{path::PathBuf, process::Command};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() != Ok("unix") {
        return;
    }
    println!("cargo:rerun-if-env-changed=CONDA_PREFIX");
    let prefix = std::env::var_os("CONDA_PREFIX")
        .map(PathBuf::from)
        .or_else(gdal_prefix);
    let Some(prefix) = prefix else {
        return;
    };
    let library = prefix.join("lib");
    if library.is_dir() {
        println!("cargo:rustc-link-search=native={}", library.display());
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", library.display());
    }
}

fn gdal_prefix() -> Option<PathBuf> {
    let output = Command::new("gdal-config").arg("--prefix").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let prefix = String::from_utf8(output.stdout).ok()?;
    let prefix = prefix.trim();
    (!prefix.is_empty()).then(|| PathBuf::from(prefix))
}
