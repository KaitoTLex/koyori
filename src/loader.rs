use std::{
    fs::File,
    io::Read,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

// Passive, bounded inspection for scripts and the two little-endian ELF64 targets.
pub fn interpreter(path: &Path) -> Option<PathBuf> {
    let file = File::open(path).ok()?;
    let mut header = [0; 256];
    let n = (&file).read(&mut header).ok()?;
    if header.starts_with(b"#!") {
        return std::str::from_utf8(&header[2..n])
            .ok()?
            .split_whitespace()
            .next()
            .map(Into::into);
    }
    if n < 64 || !header.starts_with(b"\x7fELF\x02\x01") || header[54..56] != [56, 0] {
        return None;
    }
    let word = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    let table = word(&header[32..40]);
    for i in 0..u64::from(u16::from_le_bytes([header[56], header[57]])).min(128) {
        let mut entry = [0; 56];
        file.read_exact_at(&mut entry, table.checked_add(i * 56)?)
            .ok()?;
        if entry[..4] == 3u32.to_le_bytes() {
            let len = word(&entry[32..40]);
            if !(2..=4096).contains(&len) {
                return None;
            }
            let mut buf = vec![0; len as usize];
            file.read_exact_at(&mut buf, word(&entry[8..16])).ok()?;
            return Some(std::str::from_utf8(buf.strip_suffix(&[0])?).ok()?.into());
        }
    }
    None
}
