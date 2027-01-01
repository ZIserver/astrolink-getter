use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=wit");
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let wit = manifest_dir.join("wit");
    assert!(
        wit.join("deps/astrobox-psys-web-v5.wit").is_file(),
        "API v5 WIT is missing in {}",
        wit.display()
    );
    let wit = wit.canonicalize().expect("resolve WIT directory");
    let wit = wit.to_str().expect("UTF-8 WIT path").replace('\\', "/");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(
        out.join("bindings.rs"),
        format!(
            "wit_bindgen::generate!({{ path: {wit:?}, world: \"astrolink-getter-v5\", generate_all }});"
        ),
    )
    .expect("write generated bindings");
}
