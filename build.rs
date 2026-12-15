use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=src/storage/current.sql");
    println!("cargo:rerun-if-changed=src/storage/historical_migration_impact.json");
    println!("cargo:rerun-if-changed=src/storage/migration_names.rs");
    println!("cargo:rerun-if-changed=src/storage/migration_executor.rs");
    println!("cargo:rerun-if-changed=scripts/schema_files.py");
    println!("cargo:rerun-if-env-changed=PYTHON");
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let pending = fs::read_dir(root.join("migrations"))
        .expect("read migrations")
        .any(|entry| {
            let name = entry.expect("read migration entry").file_name();
            let name = name.to_str().expect("UTF-8 migration name");
            name.starts_with("next_") && name.ends_with(".sql")
        });
    let schema = if pending {
        let output = PathBuf::from(env::var_os("OUT_DIR").expect("build output directory"));
        let python = env::var_os("PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        let result = Command::new(python)
            .arg(root.join("scripts/schema_files.py"))
            .arg("--cargo")
            .arg("--preview")
            .arg(&output)
            .status()
            .expect("start schema generator for pending migration");
        assert!(result.success(), "schema generator failed");
        output
    } else {
        root.join("src/storage")
    };
    println!("cargo:rustc-env=SHELLBOY_SCHEMA_DIR={}", schema.display());
}
