//! Embed the application icon and version metadata into the Windows binary.
//!
//! The Windows build targets `x86_64-pc-windows-gnu`, whose toolchain ships
//! no `windres`, so `winresource`/`embed-resource` cannot run, and GNU `ld`
//! will not accept a raw `.res` file. This script therefore emits the COFF object
//! itself — a `.rsrc` section plus `ADDR32NB` relocations — which is what
//! `windres -O coff` produces, minus the external tool.
//!
//! Resource directory layout (PE spec):
//!   root: [type -> subdir]   3 = RT_ICON, 14 = RT_GROUP_ICON, 16 = RT_VERSION
//!   type: [name -> subdir]   the icon id; 1 for the group and the version
//!   name: [lang -> data]     language 0
//!   data: RVA, size, codepage, reserved
//!
//! Directory offsets are relative to the start of `.rsrc`; the data RVA is an
//! absolute RVA, so it is left as zero and patched by the linker through a
//! relocation.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // Only the Windows binary carries PE resources. Other targets use the
    // PNG icon at runtime (`include_bytes!` in src/main.rs), so there is
    // nothing to generate here.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

fn embed_windows_resources() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico_path = manifest.join("assets").join("icon.ico");

    let Ok(ico) = std::fs::read(&ico_path) else {
        println!("cargo:warning=assets/icon.ico missing; building without an app icon");
        return;
    };

    let obj_path = out_dir.join("resources.o");
    match build_object(&obj_path, &ico) {
        Ok(()) => println!("cargo:rustc-link-arg={}", obj_path.display()),
        Err(e) => println!("cargo:warning=could not build resource object: {e}"),
    }
}

struct Entry {
    ty: u16,
    name: u16,
    data: Vec<u8>,
}

struct IconImage {
    width: u8,
    height: u8,
    bpp: u16,
    data: Vec<u8>,
}

fn build_object(path: &std::path::Path, ico: &[u8]) -> std::io::Result<()> {
    let images = split_ico(ico)?;

    // RT_ICON = 3, RT_GROUP_ICON = 14, RT_VERSION = 16.
    let mut entries = Vec::new();
    for (i, img) in images.iter().enumerate() {
        entries.push(Entry {
            ty: 3,
            name: i as u16 + 1,
            data: img.data.clone(),
        });
    }
    entries.push(Entry {
        ty: 14,
        name: 1,
        data: group_icon(&images),
    });
    entries.push(Entry {
        ty: 16,
        name: 1,
        data: version_info(),
    });

    let (section, rva_offsets) = build_rsrc(&entries);
    write_coff(path, &section, &rva_offsets)
}

fn split_ico(ico: &[u8]) -> std::io::Result<Vec<IconImage>> {
    if ico.len() < 6 {
        return Err(std::io::Error::other("ico too short"));
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 6 + i * 16;
        if off + 16 > ico.len() {
            return Err(std::io::Error::other("truncated ico directory"));
        }
        let w = ico[off];
        let h = ico[off + 1];
        let bpp = u16::from_le_bytes([ico[off + 6], ico[off + 7]]);
        let size =
            u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]]) as usize;
        let data_off =
            u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]])
                as usize;
        if data_off + size > ico.len() {
            return Err(std::io::Error::other("truncated ico data"));
        }
        out.push(IconImage {
            width: w,
            height: h,
            bpp,
            data: ico[data_off..data_off + size].to_vec(),
        });
    }
    Ok(out)
}

fn group_icon(images: &[IconImage]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&0u16.to_le_bytes()); // reserved
    v.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    v.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (i, img) in images.iter().enumerate() {
        v.push(img.width);
        v.push(img.height);
        v.push(0); // colour count
        v.push(0); // reserved
        v.extend_from_slice(&1u16.to_le_bytes()); // planes
        v.extend_from_slice(&img.bpp.to_le_bytes());
        v.extend_from_slice(&(img.data.len() as u32).to_le_bytes());
        v.extend_from_slice(&(i as u16 + 1).to_le_bytes()); // RT_ICON id
    }
    v
}

fn version_info() -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let mut parts: Vec<u16> = version
        .split('.')
        .map(|p| p.parse::<u16>().unwrap_or(0))
        .collect();
    while parts.len() < 4 {
        parts.push(0);
    }

    fn block(out: &mut Vec<u8>, key: &str, value: Option<&str>, body: impl FnOnce(&mut Vec<u8>)) {
        let start = out.len();
        out.extend_from_slice(&[0; 2]); // wLength
        out.extend_from_slice(&[0; 2]); // wValueLength
        out.extend_from_slice(&[0; 2]); // wType
        utf16z(out, key);
        align4(out);
        if let Some(v) = value {
            utf16z(out, v);
            align4(out);
        }
        body(out);
        align4(out);
        let len = (out.len() - start) as u16;
        out[start..start + 2].copy_from_slice(&len.to_le_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(&[0; 2]); // wLength
    out.extend_from_slice(&52u16.to_le_bytes()); // wValueLength = VS_FIXEDFILEINFO
    out.extend_from_slice(&0u16.to_le_bytes()); // wType = binary
    utf16z(&mut out, "VS_VERSION_INFO");
    align4(&mut out);
    out.extend_from_slice(&0xFEEF_04BDu32.to_le_bytes());
    out.extend_from_slice(&0x0001_0000u32.to_le_bytes());
    for _ in 0..2 {
        for p in &parts {
            out.extend_from_slice(&(*p as u32).to_le_bytes());
        }
    }
    for _ in 0..4 {
        out.extend_from_slice(&0u32.to_le_bytes());
    }

    let v = version.clone();
    block(&mut out, "StringFileInfo", None, |out| {
        block(out, "040904B0", None, |out| {
            for (k, val) in [
                ("CompanyName", ""),
                ("FileDescription", "A desktop file manager for dufs servers"),
                ("FileVersion", v.as_str()),
                ("InternalName", "dufs-desktop"),
                ("OriginalFilename", "dufs-desktop.exe"),
                ("ProductName", "dufs-desktop"),
                ("ProductVersion", v.as_str()),
            ] {
                block(out, k, Some(val), |_| {});
            }
        });
    });
    block(&mut out, "VarFileInfo", None, |out| {
        let start = out.len();
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(&4u16.to_le_bytes()); // two WORDs
        out.extend_from_slice(&0u16.to_le_bytes());
        utf16z(out, "Translation");
        align4(out);
        out.extend_from_slice(&0x0409u16.to_le_bytes()); // en-US
        out.extend_from_slice(&0x04B0u16.to_le_bytes()); // Unicode
        let len = (out.len() - start) as u16;
        out[start..start + 2].copy_from_slice(&len.to_le_bytes());
    });

    align4(&mut out);
    let total = out.len() as u16;
    out[0..2].copy_from_slice(&total.to_le_bytes());
    out
}

fn utf16z(out: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
}

fn align4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Lay out `.rsrc`, returning it plus the offsets whose leading DWORD is an
/// RVA the linker has to fill in.
fn build_rsrc(entries: &[Entry]) -> (Vec<u8>, Vec<usize>) {
    const DIR_HEADER: usize = 16;
    const DIR_ENTRY: usize = 8;
    const DATA_ENTRY: usize = 16;

    let mut types: Vec<u16> = entries.iter().map(|e| e.ty).collect();
    types.sort_unstable();
    types.dedup();

    let mut cursor = DIR_HEADER + types.len() * DIR_ENTRY;
    let mut type_dirs: Vec<(u16, usize, Vec<u16>)> = Vec::new();
    for ty in &types {
        let names: Vec<u16> = entries
            .iter()
            .filter(|e| e.ty == *ty)
            .map(|e| e.name)
            .collect();
        type_dirs.push((*ty, cursor, names.clone()));
        cursor += DIR_HEADER + names.len() * DIR_ENTRY;
    }

    let mut lang_dirs: Vec<(u16, u16, usize)> = Vec::new();
    for (ty, _, names) in &type_dirs {
        for name in names {
            lang_dirs.push((*ty, *name, cursor));
            cursor += DIR_HEADER + DIR_ENTRY;
        }
    }

    let mut data_desc: Vec<usize> = Vec::new();
    for _ in entries {
        data_desc.push(cursor);
        cursor += DATA_ENTRY;
    }

    let mut payload: Vec<usize> = Vec::new();
    for e in entries {
        payload.push(cursor);
        cursor += e.data.len();
        cursor = (cursor + 3) & !3;
    }

    let mut sec = vec![0u8; cursor];

    put_dir_header(&mut sec, 0, types.len() as u16);
    for (i, (ty, off, _)) in type_dirs.iter().enumerate() {
        put_dir_entry(&mut sec, DIR_HEADER + i * DIR_ENTRY, *ty as u32, *off);
    }

    for (ty, off, names) in &type_dirs {
        put_dir_header(&mut sec, *off, names.len() as u16);
        for (i, name) in names.iter().enumerate() {
            let lang = lang_dirs
                .iter()
                .find(|(t, n, _)| t == ty && n == name)
                .map(|(_, _, o)| *o)
                .unwrap_or(0);
            put_dir_entry(
                &mut sec,
                off + DIR_HEADER + i * DIR_ENTRY,
                *name as u32,
                lang,
            );
        }
    }

    for (ty, name, off) in &lang_dirs {
        put_dir_header(&mut sec, *off, 1);
        let idx = entries
            .iter()
            .position(|e| e.ty == *ty && e.name == *name)
            .unwrap_or(0);
        put_data_entry_ref(&mut sec, off + DIR_HEADER, 0, data_desc[idx]);
    }

    // Data descriptions. The RVA field starts as the payload's offset inside
    // the section; the ADDR32NB relocation adds the section's final address on
    // top, which is what turns it into an absolute RVA.
    for (i, e) in entries.iter().enumerate() {
        let at = data_desc[i];
        sec[at..at + 4].copy_from_slice(&(payload[i] as u32).to_le_bytes());
        sec[at + 4..at + 8].copy_from_slice(&(e.data.len() as u32).to_le_bytes());
    }

    for (i, e) in entries.iter().enumerate() {
        sec[payload[i]..payload[i] + e.data.len()].copy_from_slice(&e.data);
    }

    (sec, data_desc)
}

fn put_dir_header(sec: &mut [u8], at: usize, id: u16) {
    sec[at + 12..at + 14].copy_from_slice(&0u16.to_le_bytes()); // named entries
    sec[at + 14..at + 16].copy_from_slice(&id.to_le_bytes());
}

/// Directory entry pointing at a subdirectory (high bit set).
fn put_dir_entry(sec: &mut [u8], at: usize, id: u32, target: usize) {
    sec[at..at + 4].copy_from_slice(&id.to_le_bytes());
    sec[at + 4..at + 8].copy_from_slice(&((target as u32) | 0x8000_0000).to_le_bytes());
}

/// Directory entry pointing at a data description (high bit clear).
fn put_data_entry_ref(sec: &mut [u8], at: usize, id: u32, target: usize) {
    sec[at..at + 4].copy_from_slice(&id.to_le_bytes());
    sec[at + 4..at + 8].copy_from_slice(&(target as u32).to_le_bytes());
}

fn write_coff(path: &std::path::Path, data: &[u8], rva_offsets: &[usize]) -> std::io::Result<()> {
    // COFF machine type and relocation type follow the target architecture.
    // ADDR32NB means "add the section's RVA" on both, but the relocation
    // numbers differ: 0x0003 on AMD64, 0x0002 on ARM64.
    let (machine, rel_addr32nb): (u16, u16) =
        match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => (0xAA64, 0x0002), // IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB
            _ => (0x8664, 0x0003),             // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
        };
    const SECTION_CHAR: u32 = 0x4000_0040; // CNT_INITIALIZED_DATA | MEM_READ
    const FILE_HEADER: usize = 20;
    const SECTION_HEADER: usize = 40;
    const SYMBOL: usize = 18;
    const RELOC: usize = 10;

    let mut body = data.to_vec();
    while body.len() % 4 != 0 {
        body.push(0);
    }

    // One symbol naming the section, so the relocations have something to
    // resolve against. Name goes into the string table: index 0 holds its
    // length, so the name starts at offset 4.
    let symbol_name = b".rsrc";
    let string_table: Vec<u8> = {
        let mut t = Vec::new();
        let len = 4 + symbol_name.len() + 1;
        t.extend_from_slice(&(len as u32).to_le_bytes());
        t.extend_from_slice(symbol_name);
        t.push(0);
        t
    };
    // Symbol value is an offset into `.rsrc` when the section number is > 0.
    // Value 0 + section 1 means "start of .rsrc".
    let symbol_count: u32 = 1;

    let body_ptr = FILE_HEADER + SECTION_HEADER;
    let reloc_ptr = body_ptr + body.len();
    let sym_ptr = reloc_ptr + rva_offsets.len() * RELOC;
    let mut out = Vec::with_capacity(sym_ptr + SYMBOL + string_table.len());

    // IMAGE_FILE_HEADER
    out.extend_from_slice(&machine.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    out.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    out.extend_from_slice(&(sym_ptr as u32).to_le_bytes()); // PointerToSymbolTable
    out.extend_from_slice(&symbol_count.to_le_bytes()); // NumberOfSymbols
    out.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    out.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER
    out.extend_from_slice(b".rsrc\0\0\0");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes()); // VirtualSize
    out.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    out.extend_from_slice(&(body.len() as u32).to_le_bytes()); // SizeOfRawData
    out.extend_from_slice(&(body_ptr as u32).to_le_bytes()); // PointerToRawData
    out.extend_from_slice(&(reloc_ptr as u32).to_le_bytes()); // PointerToRelocations
    out.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    out.extend_from_slice(&(rva_offsets.len() as u16).to_le_bytes()); // NumberOfRelocations
    out.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    out.extend_from_slice(&SECTION_CHAR.to_le_bytes());

    out.extend_from_slice(&body);

    // Relocations: SymbolTableIndex 0 selects our single `.rsrc` symbol.
    for off in rva_offsets {
        out.extend_from_slice(&(*off as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex
        out.extend_from_slice(&rel_addr32nb.to_le_bytes());
    }

    // IMAGE_SYMBOL (18 bytes): name via string table (zeroes + offset),
    // value 0, section 1, type 0, storage class 3 (STATIC), aux count 0.
    out.extend_from_slice(&0u32.to_le_bytes()); // string table offset 0
    out.extend_from_slice(&4u32.to_le_bytes()); // -> first string
    out.extend_from_slice(&0u32.to_le_bytes()); // Value
    out.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber
    out.extend_from_slice(&0u16.to_le_bytes()); // Type
    out.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
    out.push(0); // NumberOfAuxSymbols

    out.extend_from_slice(&string_table);

    std::fs::write(path, out)
}
