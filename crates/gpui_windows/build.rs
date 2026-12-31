#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

//! Release builds for Windows embed the HLSL shaders as DXBC bytecode (`shaders_bytes.rs` in
//! `OUT_DIR`); debug builds compile them at run time instead.
//!
//! - On a Windows host the shaders are compiled with `fxc.exe` (`GPUI_FXC_PATH`, `PATH`, or the
//!   newest Windows SDK), as before.
//! - On any other host (cross builds, e.g. `cargo xwin` on macOS or Linux):
//!   - with `GPUI_FXC_PATH` set, that command is run with fxc's arguments (for example
//!     `fxc-wine.sh`, which runs the real fxc.exe under Wine);
//!   - otherwise the checked-in bytecode in `src/shaders_dxbc/` is embedded. It was compiled by
//!     the real fxc.exe with the same arguments; `SOURCE_SHA256` records the shader sources it
//!     came from, and the build fails if they no longer match (run `regenerate-shaders.sh`).
//!
//! On a Windows host the freshly compiled bytecode is also compared with the checked-in copy,
//! and a mismatch is reported as a warning, so a stale or wrong copy shows up in Windows builds.

use std::path::{Path, PathBuf};

/// Every (module, source file) pair; each has a `<module>_vertex` and `<module>_fragment` entry.
const MODULES: &[(&str, &str)] = &[
    ("quad", "shaders.hlsl"),
    ("shadow", "shaders.hlsl"),
    ("path_rasterization", "shaders.hlsl"),
    ("path_sprite", "shaders.hlsl"),
    ("underline", "shaders.hlsl"),
    ("monochrome_sprite", "shaders.hlsl"),
    ("subpixel_sprite", "shaders.hlsl"),
    ("polychrome_sprite", "shaders.hlsl"),
    ("emoji_rasterization", "color_text_raster.hlsl"),
];

/// The source files the checked-in bytecode is compiled from, in `SOURCE_SHA256` order.
const SOURCES: &[&str] = &["shaders.hlsl", "color_text_raster.hlsl"];

fn main() {
    let target_windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    // The library embeds bytecode only without debug assertions (see `shader_resources`).
    let embeds_bytecode = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();
    if !(target_windows && embeds_bytecode) {
        return;
    }

    let src = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("src");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let prebuilt = src.join("shaders_dxbc");
    for source in SOURCES {
        println!("cargo:rerun-if-changed={}", src.join(source).display());
    }
    println!("cargo:rerun-if-changed={}", prebuilt.display());
    println!("cargo:rerun-if-env-changed=GPUI_FXC_PATH");

    let rust_binding_path = out_dir.join("shaders_bytes.rs");
    let fxc = fxc::find(cfg!(windows));
    match fxc {
        Some(fxc) => {
            let compiled = fxc::compile_all(&fxc, &src, &out_dir);
            if cfg!(windows) {
                prebuilt::warn_if_different(&prebuilt, &compiled);
            }
            write_binding(&rust_binding_path, &compiled);
        }
        None => {
            prebuilt::check_sources(&src, &prebuilt);
            let blobs = MODULES
                .iter()
                .flat_map(|(module, _)| {
                    ["vertex", "fragment"].map(|stage| {
                        let path = prebuilt.join(prebuilt::file_name(module, stage));
                        let bytes = std::fs::read(&path).unwrap_or_else(|e| {
                            panic!("couldn't read prebuilt shader {}: {e}", path.display())
                        });
                        (const_name(module, stage), bytes)
                    })
                })
                .collect::<Vec<_>>();
            write_binding(&rust_binding_path, &blobs);
        }
    }
}

fn const_name(module: &str, stage: &str) -> String {
    format!("{}_{}_BYTES", module.to_uppercase(), stage.to_uppercase())
}

fn write_binding(path: &Path, blobs: &[(String, Vec<u8>)]) {
    use std::fmt::Write;
    let mut out = String::new();
    for (name, bytes) in blobs {
        write!(out, "const {name}: &[u8] = &[").unwrap();
        for (i, b) in bytes.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            write!(out, "{b}").unwrap();
        }
        out.push_str("];\n");
    }
    std::fs::write(path, out).expect("Failed to write shaders_bytes.rs");
}

mod fxc {
    use std::{
        path::{Path, PathBuf},
        process::{self, Command},
    };

    use super::MODULES;

    /// `GPUI_FXC_PATH` anywhere; on a Windows host also `PATH` and the newest Windows SDK
    /// (and a missing fxc.exe is an error there, as before).
    pub fn find(windows_host: bool) -> Option<String> {
        if let Ok(path) = std::env::var("GPUI_FXC_PATH")
            && !path.is_empty()
        {
            if Path::new(&path).exists() {
                return Some(path);
            }
            println!("cargo::error=GPUI_FXC_PATH is set but {path} does not exist");
            process::exit(1);
        }
        if !windows_host {
            return None;
        }

        // NOTE: This has to be `where.exe` on Windows, not `where`, it must be ended with `.exe`
        if let Ok(output) = Command::new("where.exe").arg("fxc.exe").output()
            && output.status.success()
        {
            let path = String::from_utf8_lossy(&output.stdout);
            if let Some(first) = path.lines().next() {
                return Some(first.trim().to_string());
            }
        }

        #[cfg(windows)]
        if let Ok(Some(path)) = find_latest_windows_sdk_binary("fxc.exe") {
            return Some(path.to_string_lossy().into_owned());
        }

        panic!("Failed to find fxc.exe");
    }

    /// Locate `binary` in the newest installed Windows SDK.
    #[cfg(windows)]
    fn find_latest_windows_sdk_binary(
        binary: &str,
    ) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
        let key = windows_registry::LOCAL_MACHINE
            .open("SOFTWARE\\WOW6432Node\\Microsoft\\Microsoft SDKs\\Windows\\v10.0")?;

        let install_folder: String = key.get_string("InstallationFolder")?; // "C:\Program Files (x86)\Windows Kits\10\"
        let install_folder_bin = Path::new(&install_folder).join("bin");

        let mut versions: Vec<_> = std::fs::read_dir(&install_folder_bin)?
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();

        versions.sort_by_key(|s| {
            s.split('.')
                .filter_map(|p| p.parse().ok())
                .collect::<Vec<u32>>()
        });

        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => Err(format!(
                "Unsupported architecture: {}",
                std::env::consts::ARCH
            ))?,
        };

        if let Some(highest_version) = versions.last() {
            return Ok(Some(
                install_folder_bin
                    .join(highest_version)
                    .join(arch)
                    .join(binary),
            ));
        }

        Ok(None)
    }

    /// Compiles every module's vertex and fragment shader; returns (const name, bytecode).
    pub fn compile_all(fxc: &str, src: &Path, out_dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut blobs = Vec::new();
        for (module, source) in MODULES {
            let shader_path = src.join(source);
            for (stage, target, suffix) in
                [("vertex", "vs_4_1", "vs"), ("fragment", "ps_4_1", "ps")]
            {
                let output = out_dir.join(format!("{module}_{suffix}.h"));
                let const_name = super::const_name(module, stage);
                compile(
                    fxc,
                    &format!("{module}_{stage}"),
                    &output,
                    &const_name,
                    &shader_path,
                    target,
                );
                blobs.push((const_name, parse_header(&output)));
            }
        }
        blobs
    }

    fn compile(
        fxc: &str,
        entry_point: &str,
        output_path: &PathBuf,
        var_name: &str,
        shader_path: &PathBuf,
        target: &str,
    ) {
        let output = Command::new(fxc)
            .args(["/T", target, "/E", entry_point, "/Fh"])
            .arg(output_path)
            .args(["/Vn", var_name, "/O3"])
            .arg(shader_path)
            .output();

        match output {
            Ok(result) => {
                if result.status.success() {
                    return;
                }
                println!(
                    "cargo::error=Shader compilation failed for {}:\n{}{}",
                    entry_point,
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
                process::exit(1);
            }
            Err(e) => {
                println!("cargo::error=Failed to run fxc for {}: {}", entry_point, e);
                process::exit(1);
            }
        }
    }

    /// The bytes of fxc's `/Fh` header: `const BYTE name[] = { 68,  88, ... };` (decimal or hex).
    fn parse_header(path: &Path) -> Vec<u8> {
        let header = std::fs::read_to_string(path).expect("Failed to read header file");
        let start = header.find("const BYTE").expect("no `const BYTE` in fxc header");
        let body = &header[start..];
        let open = body.find('{').expect("no `{` in fxc header");
        let close = body.find('}').expect("no `}` in fxc header");
        body[open + 1..close]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let parsed = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                    Some(hex) => u8::from_str_radix(hex, 16),
                    None => s.parse::<u8>(),
                };
                parsed.unwrap_or_else(|e| panic!("bad byte {s:?} in fxc header: {e}"))
            })
            .collect()
    }
}

mod prebuilt {
    use std::path::Path;

    use sha2::{Digest, Sha256};

    use super::{MODULES, SOURCES};

    pub fn file_name(module: &str, stage: &str) -> String {
        format!("{module}_{stage}.dxbc")
    }

    /// `shasum -a 256`-style lines for the sources (CRLF read as LF, so a Windows checkout with
    /// `core.autocrlf` hashes the same).
    pub fn source_hashes(src: &Path) -> String {
        let mut out = String::new();
        for source in SOURCES {
            let text = std::fs::read(src.join(source)).expect("Failed to read shader source");
            let mut normalized = Vec::with_capacity(text.len());
            for (i, &b) in text.iter().enumerate() {
                if !(b == b'\r' && text.get(i + 1) == Some(&b'\n')) {
                    normalized.push(b);
                }
            }
            let digest = Sha256::digest(&normalized);
            let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            out.push_str(&format!("{hex}  {source}\n"));
        }
        out
    }

    pub fn check_sources(src: &Path, prebuilt: &Path) {
        let expected = std::fs::read_to_string(prebuilt.join("SOURCE_SHA256"))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        let actual = source_hashes(src);
        if expected != actual {
            // One line: cargo only reads the first line of a `cargo::error=`.
            let one_line = |s: &str| s.trim().replace('\n', "; ");
            println!(
                "cargo::error=gpui_windows: the checked-in shader bytecode (src/shaders_dxbc) is \
                 stale: it was compiled from other shader sources. Regenerate it with \
                 crates/gpui_windows/regenerate-shaders.sh (real fxc.exe, natively or under \
                 Wine), or set GPUI_FXC_PATH to an fxc to compile them in this build. \
                 SOURCE_SHA256: [{}], sources now: [{}]",
                one_line(&expected),
                one_line(&actual)
            );
            std::process::exit(1);
        }
    }

    pub fn warn_if_different(prebuilt: &Path, compiled: &[(String, Vec<u8>)]) {
        let mut i = 0;
        for (module, _) in MODULES {
            for stage in ["vertex", "fragment"] {
                let path = prebuilt.join(file_name(module, stage));
                let same = std::fs::read(&path).is_ok_and(|bytes| bytes == compiled[i].1);
                if !same {
                    println!(
                        "cargo::warning=gpui_windows: fxc's {module}_{stage} differs from {}: \
                         cross builds would embed different bytecode (regenerate-shaders.sh)",
                        path.display()
                    );
                }
                i += 1;
            }
        }
    }
}
