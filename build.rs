//! Embeds the manifest, the icon and the version details. The resource file is written by hand, so
//! no resource compiler or extra crate is needed.

use std::path::Path;

fn main() {
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/hazeshot.ico");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("hazeshot.res");
    let icon = std::fs::read(Path::new(&root).join("assets/hazeshot.ico")).unwrap();
    std::fs::write(&out, resources(&icon)).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
    // Load DLLs only from System32, never from the folder the exe happens to be in.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{root}\\app.manifest");
}

fn resources(icon: &[u8]) -> Vec<u8> {
    const ICON: u16 = 3;
    const ICON_GROUP: u16 = 14;
    const VERSION: u16 = 16;
    let mut out = Vec::new();
    add(&mut out, 0, 0, &[]); // every resource file starts with an empty entry
    let count = u16::from_le_bytes([icon[4], icon[5]]);
    let mut group = icon[..6].to_vec();
    for id in 1..=count {
        let entry = &icon[6 + 16 * (id as usize - 1)..][..16];
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        add(&mut out, ICON, id, &icon[number(12)..][..number(8)]);
        // The same entry, with the id of the image in place of its position in the file.
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    add(&mut out, ICON_GROUP, 1, &group);
    add(&mut out, VERSION, 1, &version());
    out
}

fn add(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    const ENGLISH: u16 = 0x0409;
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes()); // size of this header
    for half in [0xFFFF, kind, 0xFFFF, id, 0, 0, 0, if kind == 0 { 0 } else { ENGLISH }] {
        out.extend(half.to_le_bytes());
    }
    out.extend([0; 8]);
    out.extend(data);
    pad(out);
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// The details shown in the file properties.
fn version() -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap().parse::<u32>().unwrap();
    let (high, low) = (part("MAJOR") << 16 | part("MINOR"), part("PATCH") << 16);
    // VS_FIXEDFILEINFO: signature, structure version, file and product version, flags, Windows, app.
    let fixed = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0];
    let fixed: Vec<u8> = fixed.iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", "HazeShot"),
        ("FileVersion", &version),
        ("InternalName", "HazeShot"),
        ("OriginalFilename", "HazeShot.exe"),
        ("ProductName", "HazeShot"),
        ("ProductVersion", &version),
    ]
    .iter()
    .map(|(key, value)| node(key, true, &utf16(value), &[]))
    .collect();
    let table = node("040904B0", true, &[], &strings);
    let translation = node("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let children = [node("StringFileInfo", true, &[], &[table]), node("VarFileInfo", true, &[], &[translation])];
    node("VS_VERSION_INFO", false, &fixed, &children)
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One block of the version tree. Text lengths count characters, all others count bytes.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let length = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend((length as u16).to_le_bytes());
    out.extend((text as u16).to_le_bytes());
    out.extend(utf16(key));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let size = out.len() as u16;
    out[..2].copy_from_slice(&size.to_le_bytes());
    out
}
