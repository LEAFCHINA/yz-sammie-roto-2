//! CLI helper emitting the macOS Classic Carbon `.rsrc` PiPL file for `YZSammieRoto2.plugin`.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let out_path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("YZSammieRoto2.rsrc"));
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).expect("create output directory for .rsrc");
    }
    let bytes = sammie_roto_2::macos_pipl::build_macos_rsrc();
    fs::write(&out_path, &bytes).expect("write macOS .rsrc file");
    println!("Wrote {} ({} bytes)", out_path.display(), bytes.len());
}
