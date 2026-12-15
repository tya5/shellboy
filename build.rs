use std::{collections::BTreeSet, fs};

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=src/storage/migration_names.rs");
    let expected: BTreeSet<_> = fs::read_dir("migrations")
        .expect("read migrations directory")
        .map(|entry| entry.expect("read migration entry").file_name())
        .filter_map(|name| {
            name.into_string()
                .expect("UTF-8 migration filename")
                .strip_suffix(".sql")
                .map(str::to_owned)
        })
        .collect();
    let names = fs::read_to_string("src/storage/migration_names.rs").expect("read migration names");
    let actual: BTreeSet<_> = names
        .lines()
        .filter_map(|line| {
            line.split_once(", \"")?
                .1
                .split_once('"')
                .map(|(name, _)| name)
        })
        .map(str::to_owned)
        .collect();
    assert_eq!(
        actual, expected,
        "migration registry is stale; run python3 scripts/schema_files.py --prepare"
    );
}
