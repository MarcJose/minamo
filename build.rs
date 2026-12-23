// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

use std::fmt::Write;
use std::path::Path;

/// Puts the catalogues of `po/` into the program, as a list of language and text.
fn main() -> std::io::Result<()> {
    let po = Path::new(env!("CARGO_MANIFEST_DIR")).join("po");
    println!("cargo:rerun-if-changed={}", po.display());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&po)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "po") {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        }
    }
    files.sort();
    let mut code = String::from("const CATALOGUES: &[(&str, &str)] = &[\n");
    for path in files {
        let language = path.file_stem().unwrap_or_default().display().to_string();
        let path = path.display().to_string();
        let _ = writeln!(code, "    ({language:?}, include_str!({path:?})),");
    }
    code.push_str("];\n");
    let folder = std::env::var_os("OUT_DIR").unwrap_or_default();
    std::fs::write(Path::new(&folder).join("catalogues.rs"), code)
}
