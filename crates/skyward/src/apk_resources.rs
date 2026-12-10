//! Read the two application attributes shown in the thaw list. APK manifests
//! and resource tables use AOSP's `ResourceTypes.h` chunk layout. Resource
//! names need not be present (release builds can shorten even the file names).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

mod table;
use table::{Chunk, Pool, Value, uint, ushort};

const MANIFEST_LIMIT: usize = 2 << 20;
const TABLE_LIMIT: usize = 32 << 20;
const TABLE_BUDGET: usize = 48 << 20;
const ICON_LIMIT: usize = 2 << 20;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Limit the directory before zip indexes it. Android APKs are single-disk
/// classic ZIP archives. Large downloads in assets never need to be inflated.
fn open_zip(path: &Path) -> Option<ZipArchive<BufReader<File>>> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let tail_len = len.min(65_535 + 22);
    file.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail).ok()?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let directory = tail.get(end..)?;
    if usize::from(ushort(directory, 20)?) + 22 != directory.len()
        || uint(directory, 4)? != 0
        || ushort(directory, 10)? > 48_000
        || uint(directory, 12)? > 8 << 20
        || u64::from(uint(directory, 16)?) + u64::from(uint(directory, 12)?) != len - directory.len() as u64
        || tail.get(end.saturating_sub(20)..end.saturating_sub(16)) == Some(b"PK\x06\x07")
    {
        return None;
    }
    file.rewind().ok()?;
    ZipArchive::new(BufReader::with_capacity(32 << 10, file)).ok()
}

fn entry(zip: &mut ZipArchive<BufReader<File>>, name: &str, limit: usize) -> Option<Vec<u8>> {
    let member = zip.by_name(name).ok()?;
    let len = usize::try_from(member.size()).ok()?;
    if len > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    member.take(len as u64 + 1).read_to_end(&mut bytes).ok()?;
    (len == bytes.len()).then_some(bytes)
}

#[derive(Default)]
struct Manifest {
    package: String,
    split: bool,
    label: Option<Value>,
    icon: Option<Value>,
}

/// Match the unqualified package attribute and the framework's two resource
/// IDs. The namespace/name fallback also accepts manifests without a resource
/// map. Only the root's application may supply its identity.
fn manifest(bytes: &[u8], expected: Option<&str>) -> Option<Manifest> {
    let xml = Chunk::new(bytes)?;
    if xml.kind != 0x0003 {
        return None;
    }
    let mut pool = None;
    let mut map: &[u8] = &[];
    let mut result = Manifest::default();
    let mut depth = 0usize;
    for node in xml.children() {
        match node.kind {
            0x0001 => pool = Some(Pool::new(node)?),
            0x0180 => map = node.body(),
            0x0103 => depth = depth.checked_sub(1)?,
            0x0102 => {
                depth += 1;
                if depth > 2 {
                    continue;
                }
                let pool = pool?;
                let ext = node.body();
                let element = pool.get(uint(ext, 4)?)?;
                if depth == 1 && element != "manifest" {
                    return None;
                }
                if depth == 2 && element != "application" {
                    continue;
                }
                let start = usize::from(ushort(ext, 8)?);
                let stride = usize::from(ushort(ext, 10)?);
                let count = usize::from(ushort(ext, 12)?);
                if start < 20 || stride < 20 || count > 1024 {
                    return None;
                }
                let attributes = ext.get(start..start + count * stride)?;
                for attr in attributes.chunks_exact(stride) {
                    let ns = uint(attr, 0)?;
                    let name_at = uint(attr, 4)?;
                    let name = pool.get(name_at)?;
                    if depth == 1 && ns == u32::MAX {
                        match name.as_str() {
                            "package" => {
                                let Value::Text(package) = Value::typed(attr, 12, pool)? else { return None };
                                if package.is_empty() || package.len() > 255 || expected.is_some_and(|id| id != package) {
                                    return None;
                                }
                                result.package = package;
                            }
                            "split" => result.split = true,
                            _ => {}
                        }
                    } else if depth == 2 {
                        let attr_id = usize::try_from(name_at).ok()?.checked_mul(4).and_then(|k| uint(map, k)).unwrap_or(0);
                        let effective_id = match attr_id {
                            0 if pool.get(ns).as_deref() == Some("http://schemas.android.com/apk/res/android") => match name.as_str() {
                                "label" => 0x01010001,
                                "icon" => 0x01010002,
                                _ => 0,
                            },
                            id => id,
                        };
                        match effective_id {
                            0x01010001 => result.label = Value::typed(attr, 12, pool),
                            0x01010002 => result.icon = Value::typed(attr, 12, pool),
                            _ => {}
                        }
                    }
                }
                if depth == 2 || expected.is_none() {
                    return (!result.package.is_empty()).then_some(result);
                }
            }
            _ => {}
        }
    }
    (!result.package.is_empty()).then_some(result) // A configuration split may have no application element.
}

/// Discover a base APK by its declared package even when its filename was renamed.
pub(super) fn package_id(path: &Path) -> Option<String> {
    let bytes = entry(&mut open_zip(path)?, "AndroidManifest.xml", MANIFEST_LIMIT)?;
    let attrs = manifest(&bytes, None)?;
    (!attrs.split).then_some(attrs.package)
}

/// PackageManager typically names a language split `split_config.zh.apk`.
/// Use that hint to spend the read budget; the manifest and resource table
/// still determine which values actually match the package and locale.
pub(super) fn read_order<'a>(files: &'a [PathBuf], lang: &str) -> Vec<&'a Path> {
    let mut ordered: Vec<_> = files.iter().map(PathBuf::as_path).collect();
    if let Some((_, splits)) = ordered.split_first_mut() {
        let language = lang.split('-').next().unwrap_or(lang);
        splits.sort_by_cached_key(|path| {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let locale = stem.rsplit('.').next().unwrap_or("").trim_start_matches("b+");
            let mut parts = locale.split(['-', '_', '+']);
            if parts.next() != Some(language) { return 3; }
            match (lang, parts.next()) {
                ("zh-CN", Some("CN" | "rCN" | "Hans")) | ("zh-TW", Some("TW" | "rTW" | "Hant")) => 0,
                (_, None) => 1,
                _ => 2,
            }
        });
    }
    ordered.truncate(32);
    ordered
}

pub(super) fn read_apks(files: &[PathBuf], package: &str, lang: &str) -> (Option<String>, Option<Vec<u8>>) {
    let mut base = None;
    let mut tables = Vec::new();
    let mut remaining = TABLE_BUDGET;
    for (i, path) in read_order(files, lang).into_iter().enumerate() {
        let parsed = open_zip(path).and_then(|mut zip| {
            let attrs = manifest(&entry(&mut zip, "AndroidManifest.xml", MANIFEST_LIMIT)?, Some(package))?;
            Some((zip, attrs))
        });
        match parsed {
            Some((mut zip, attrs)) if attrs.split == (i != 0) => {
                if i == 0 {
                    base = Some(attrs);
                }
                if let Some(bytes) = entry(&mut zip, "resources.arsc", remaining.min(TABLE_LIMIT)) {
                    remaining -= bytes.len();
                    tables.push((path, bytes));
                }
            }
            _ if i == 0 => break,
            _ => {}
        }
    }
    let Some(base) = base else { return (None, None) };
    let label = match base.label {
        Some(Value::Text(text)) => clean_label(&text),
        Some(Value::Ref(id)) => table::resolve(&tables, id, lang, false).into_iter().find_map(|(_, text)| clean_label(&text)),
        None => None,
    };
    let icon = match base.icon {
        Some(Value::Ref(id)) => table::resolve(&tables, id, lang, true).into_iter().take(6).find_map(|(file, path)| {
            let bytes = entry(&mut open_zip(file)?, &path, ICON_LIMIT)?;
            icon_png(bytes)
        }),
        _ => None,
    };
    (label, icon)
}

/// ColorOS uses both PNG and WebP for launcher icons. Preserve alpha when
/// converting a static WebP to the format consumed by the existing UI.
fn icon_png(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(PNG) {
        return Some(bytes);
    }
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return None;
    }
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(&bytes)).ok()?;
    let (width, height) = decoder.dimensions();
    if decoder.is_animated() || width == 0 || height == 0 || width.max(height) > 1024 {
        return None;
    }
    // A VP8X canvas also contains a VP8/VP8L frame with its own dimensions.
    // Check those before the codec allocates its frame buffer.
    if bytes.get(12..16) == Some(b"VP8X") && extended_frame_size(&bytes)? != (width, height) {
        return None;
    }
    decoder.set_memory_limit(8 << 20);
    let size = decoder.output_buffer_size()?;
    if size > 4 << 20 { return None; }
    let mut pixels = vec![0; size];
    decoder.read_image(&mut pixels).ok()?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(if decoder.has_alpha() { png::ColorType::Rgba } else { png::ColorType::Rgb });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(out)
}

fn extended_frame_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut chunks = bytes.get(12..8usize.checked_add(uint(bytes, 4)? as usize)?)?;
    let mut frame = None;
    while !chunks.is_empty() {
        let len = uint(chunks, 4)? as usize;
        let data = chunks.get(8..8usize.checked_add(len)?)?;
        let size = match chunks.get(..4)? {
            b"VP8 " => Some((u32::from(ushort(data, 6)? & 0x3fff), u32::from(ushort(data, 8)? & 0x3fff))),
            b"VP8L" => {
                let flags = uint(data, 1)?;
                Some(((flags & 0x3fff) + 1, ((flags >> 14) & 0x3fff) + 1))
            }
            b"ANIM" | b"ANMF" => return None,
            _ => None,
        };
        if let Some(size) = size && frame.replace(size).is_some() { return None; }
        chunks = chunks.get(8usize.checked_add(len)?.checked_add(len & 1)?..)?;
    }
    frame
}

fn clean_label(text: &str) -> Option<String> {
    // APK strings are untrusted display text. Only show one bounded line,
    // leaving the package ID on its own line in the UI.
    let line = text.lines().next()?.trim();
    let result: String = line.chars().filter(|ch| !ch.is_control() && !matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(120).collect();
    (!result.is_empty()).then_some(result)
}

#[cfg(test)]
mod tests;
