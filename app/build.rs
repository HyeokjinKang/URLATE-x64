use std::env::var;
use std::path::PathBuf;

fn main() {
    let part = |name: &str| var(format!("CARGO_PKG_VERSION_{name}")).unwrap_or_default();
    let (major, minor, patch) = (part("MAJOR"), part("MINOR"), part("PATCH"));
    let header = format!(
        "#define VERSION_NUMBERS {major},{minor},{patch},0\n#define VERSION_TEXT \"{}\"\n",
        var("CARGO_PKG_VERSION").unwrap_or_default()
    );
    let folder = PathBuf::from(var("OUT_DIR").unwrap());
    std::fs::write(folder.join("version.h"), header).unwrap();
    println!("cargo::rerun-if-changed=res");
    embed_resource::compile("res/urlate.rc", embed_resource::ParamsIncludeDirs([folder]))
        .manifest_required()
        .unwrap();
}
