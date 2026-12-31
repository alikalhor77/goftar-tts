fn main() {
    println!("cargo:rerun-if-changed=src/assets/logo.ico");
    println!("cargo:rerun-if-changed=build.rs");
    // Step 112: exe icon fix 2. Step 111 embedded a .res
    // whose RT_GROUP_ICON entries were 18 bytes each
    // (dwBytesInRes written twice); the real
    // GRPICONDIRENTRY is 14 bytes, so Explorer could not
    // parse the group and showed the generic icon, while
    // ExtractAssociatedIcon verification false-passed on
    // that generic icon. Now: canonical empty first
    // entry, 14-byte group entries (planes=1, bitcount=32),
    // en-US language, rustc-link-arg-bin, loud failure.
    // MSVC writes .res directly (no rc.exe needed); GNU
    // keeps winresource (windres), also loud.
    #[cfg(windows)]
    embed_exe_icon();
}

/// Parse a .ico and emit an equivalent .res (RT_ICON entries
/// plus one RT_GROUP_ICON, id 1 = the application icon).
#[cfg(windows)]
fn ico_to_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    fn u16le(d: &[u8], o: usize) -> Result<u16, String> {
        d.get(o..o + 2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .ok_or_else(|| "truncated .ico".to_string())
    }
    fn u32le(d: &[u8], o: usize) -> Result<u32, String> {
        d.get(o..o + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| "truncated .ico".to_string())
    }
    if ico.len() < 6 || u16le(ico, 0)? != 0 || u16le(ico, 2)? != 1 {
        return Err("src/assets/logo.ico is not an icon file".into());
    }
    let count = u16le(ico, 4)? as usize;
    if count == 0 || ico.len() < 6 + count * 16 {
        return Err("src/assets/logo.ico has no images".into());
    }
    fn entry(out: &mut Vec<u8>, type_id: u16, name_id: u16, data: &[u8]) {
        // RESOURCEHEADER (32 bytes) + data, DWORD aligned.
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&type_id.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&name_id.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
        out.extend_from_slice(&0x1030u16.to_le_bytes()); // MOVEABLE|PURE|DISCARDABLE
        out.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId: en-US
        out.extend_from_slice(&0u32.to_le_bytes()); // Version
        out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    let mut out = Vec::new();
    // Mandatory empty first entry: DataSize=0,
    // HeaderSize=32, every other field zero (canonical
    // rc.exe output; NOT 0xFFFF type/name markers).
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    let mut group = Vec::new();
    group.extend_from_slice(&ico[0..6]); // ICONDIR header
    for i in 0..count {
        let e = 6 + i * 16;
        let size = u32le(ico, e + 8)? as usize;
        let offset = u32le(ico, e + 12)? as usize;
        let image = ico
            .get(offset..offset + size)
            .ok_or("truncated .ico image data")?;
        entry(&mut out, 3, (i + 1) as u16, image); // RT_ICON
        // GRPICONDIRENTRY is 14 bytes: width, height,
        // color count, reserved, planes, bitcount,
        // dwBytesInRes (u32, already in ico[e+8..e+12]),
        // nID (u16). Step 111 wrote dwBytesInRes twice
        // (18 bytes) and Explorer rejected the group.
        group.extend_from_slice(&ico[e..e + 4]);
        group.extend_from_slice(&1u16.to_le_bytes()); // planes
        group.extend_from_slice(&32u16.to_le_bytes()); // bitcount
        group.extend_from_slice(&ico[e + 8..e + 12]); // dwBytesInRes
        group.extend_from_slice(&((i + 1) as u16).to_le_bytes()); // nID
    }
    entry(&mut out, 14, 1, &group); // RT_GROUP_ICON, id 1
    Ok(out)
}

#[cfg(windows)]
fn embed_exe_icon() {
    let ico = std::fs::read("src/assets/logo.ico")
        .unwrap_or_else(|e| panic!("cannot read exe icon: {e}"));
    let res = ico_to_res(&ico)
        .unwrap_or_else(|e| panic!("exe icon conversion failed: {e}"));
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR set by cargo");
    let res_path = std::path::Path::new(&out_dir).join("logo.res");
    std::fs::write(&res_path, &res)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", res_path.display()));
    println!("cargo:rustc-link-arg-bin=persian-tts={}", res_path.display());
}
