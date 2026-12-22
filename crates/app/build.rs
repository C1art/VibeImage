//! Gives the Windows program its icon, version info and manifest.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=assets");
    if env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let variable = |name: &str| env::var(name).unwrap_or_default();
    let numbers = ["MAJOR", "MINOR", "PATCH"]
        .map(|part| variable(&format!("CARGO_PKG_VERSION_{part}")))
        .join(",");
    let version = variable("CARGO_PKG_VERSION");
    let assets = PathBuf::from(variable("CARGO_MANIFEST_DIR")).join("assets");
    let asset = |name: &str| assets.join(name).display().to_string().replace('\\', "/");
    let resources = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
{{
  BLOCK "StringFileInfo"
  {{
    BLOCK "040904B0"
    {{
      VALUE "CompanyName", "C1art"
      VALUE "FileDescription", "VibeImage"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "vibeimage"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "vibeimage.exe"
      VALUE "ProductName", "VibeImage"
      VALUE "ProductVersion", "{version}"
    }}
  }}
  BLOCK "VarFileInfo"
  {{
    VALUE "Translation", 0x409, 1200
  }}
}}
"#,
        icon = asset("vibeimage.ico"),
        manifest = asset("vibeimage.manifest"),
    );
    let script = PathBuf::from(variable("OUT_DIR")).join("vibeimage.rc");
    fs::write(&script, resources).expect("the build folder is writable");
    embed_resource::compile(&script, embed_resource::NONE)
        .manifest_optional()
        .expect("the resources are valid");
}
