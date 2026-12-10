use std::path::Path;

pub(super) fn ushort(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..)?.get(..2)?.try_into().ok()?))
}

pub(super) fn uint(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..)?.get(..4)?.try_into().ok()?))
}

#[derive(Clone, Copy)]
pub(super) struct Chunk<'a> {
    pub(super) kind: u16,
    data: &'a [u8],
    header: usize,
}

impl<'a> Chunk<'a> {
    pub(super) fn new(data: &'a [u8]) -> Option<Self> {
        let kind = ushort(data, 0)?;
        let header = usize::from(ushort(data, 2)?);
        let data = data.get(..uint(data, 4)? as usize)?;
        (header >= 8 && header <= data.len()).then_some(Self { kind, data, header })
    }

    pub(super) fn body(self) -> &'a [u8] {
        &self.data[self.header..]
    }

    pub(super) fn children(self) -> impl Iterator<Item = Self> {
        let mut rest = self.body();
        std::iter::from_fn(move || {
            let chunk = Self::new(rest)?;
            rest = &rest[chunk.data.len()..];
            Some(chunk)
        }).take(32_768)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pool<'a> {
    offsets: &'a [u8],
    strings: &'a [u8],
    utf8: bool,
}

impl<'a> Pool<'a> {
    pub(super) fn new(chunk: Chunk<'a>) -> Option<Self> {
        if chunk.kind != 1 || chunk.header < 28 {
            return None;
        }
        let len = (uint(chunk.data, 8)? as usize).checked_mul(4)?;
        let start = uint(chunk.data, 20)? as usize;
        let end = match uint(chunk.data, 24)? {
            0 => chunk.data.len(),
            v => v as usize,
        };
        Some(Self { offsets: chunk.body().get(..len)?, strings: chunk.data.get(start..end)?, utf8: uint(chunk.data, 16)? & 256 != 0 })
    }

    pub(super) fn get(self, index: u32) -> Option<String> {
        let at = uint(self.offsets, (index as usize).checked_mul(4)?)? as usize;
        let bytes = self.strings.get(at..)?;
        if self.utf8 {
            let mut iter = bytes.iter().copied();
            let mut length = || {
                let high = iter.next()?;
                if high & 0x80 != 0 { Some((usize::from(high & 0x7f) << 8) | usize::from(iter.next()?)) } else { Some(usize::from(high)) }
            };
            length()?; // Length of the decoded UTF-16 string.
            let len = length()?;
            let pos = bytes.len() - iter.len();
            if len > 4096 { return None; }
            Some(std::str::from_utf8(bytes.get(pos..pos + len)?).ok()?.to_owned())
        } else {
            let high = usize::from(ushort(bytes, 0)?);
            let (length, pos) = if high & 0x8000 != 0 {
                (((high & 0x7fff) << 16) | usize::from(ushort(bytes, 2)?), 4)
            } else { (high, 2) };
            if length > 2048 { return None; }
            let words = bytes.get(pos..pos + length * 2)?.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes([p[0], p[1]]));
            char::decode_utf16(words).collect::<Result<String, _>>().ok()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Value { Text(String), Ref(u32) }

impl Value {
    fn from_type(ty: u8, data: u32, pool: Pool<'_>) -> Option<Self> {
        match ty {
            3 => Some(Self::Text(pool.get(data)?)),
            1 | 7 => Some(Self::Ref(data)),
            _ => None,
        }
    }

    pub(super) fn typed(bytes: &[u8], at: usize, pool: Pool<'_>) -> Option<Self> {
        let val = bytes.get(at..)?;
        if ushort(val, 0)? < 8 { return None; }
        Self::from_type(*val.get(3)?, uint(val, 4)?, pool)
    }
}

/// Entry indexes can be dense (32- or 16-bit offsets) or sorted sparse
/// (index, offset) pairs. Only the two-byte offsets are counted in words.
fn entry_offset(index: &[u8], flags: u8, count: usize, key: u16) -> Option<usize> {
    let k = usize::from(key);
    if flags & 1 != 0 {
        let items = index.get(..count.checked_mul(4)?)?;
        let (mut low, mut high) = (0, count);
        while low < high {
            let mid = low + (high - low) / 2;
            match ushort(items, mid * 4)?.cmp(&key) {
                std::cmp::Ordering::Equal => return Some(usize::from(ushort(items, mid * 4 + 2)?) * 4),
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Less => low = mid + 1,
            }
        }
        None
    } else if k >= count {
        None
    } else if flags & 2 != 0 {
        let at = ushort(index, k * 2)?;
        (at != u16::MAX).then_some(usize::from(at) * 4)
    } else {
        let at = uint(index, k * 4)?;
        (at != u32::MAX).then_some(at as usize)
    }
}

fn get_value(chunk: Chunk<'_>, key: u16, pool: Pool<'_>) -> Option<Value> {
    let payload = uint(chunk.data, 16)? as usize;
    let index = chunk.data.get(chunk.header..payload)?;
    let at = entry_offset(index, *chunk.data.get(9)?, uint(chunk.data, 12)? as usize, key)?;
    let entry = chunk.data.get(payload..)?.get(at..)?;
    let flags = ushort(entry, 2)?;
    if flags & 1 != 0 { return None; } // complex/bag resource
    if flags & 8 != 0 {
        // Compact entries replace size with key, and store (type,data) inline.
        Value::from_type((flags >> 8) as u8, uint(entry, 4)?, pool)
    } else {
        Value::typed(entry, usize::from(ushort(entry, 0)?), pool)
    }
}

/// Rank localized values ahead of defaults. Avoid translations in another
/// script when no suitable zh-* entry is available. Default resources are
/// preferable to e.g. a French label selected only by archive iteration order.
fn rank(config: &[u8], lang: &str, icon: bool) -> Option<(u8, u16)> {
    let config = config.get(..uint(config, 0)? as usize)?;
    let language = config.get(8..10)?;
    let region = config.get(10..12)?;
    let qualifier = match (language, lang) {
        ([0, 0], _) => 1,
        (b"en", "en") => if region == [0, 0] { 4 } else { 3 },
        (b"zh", lang @ ("zh-TW" | "zh-CN")) => {
            let script = config.get(36..40);
            let wants_traditional = lang == "zh-TW";
            let traditional = matches!(region, b"TW" | b"HK" | b"MO") || script == Some(b"Hant");
            let simplified = matches!(region, b"CN" | b"SG") || script == Some(b"Hans");
            if (wants_traditional && simplified) || (!wants_traditional && traditional) { return None; }
            if (wants_traditional && region == b"TW") || (!wants_traditional && region == b"CN") { 5 }
            else if traditional || simplified { 4 } else { 3 }
        }
        _ => return None,
    };
    // Rows need only a small raster. 160/240 dpi launcher assets suffice.
    let density = ushort(config, 14)?;
    let distance = if icon { (if density == 0 || density == 65535 { 160 } else { density }).abs_diff(240) } else { 0 };
    Some((qualifier, u16::MAX - distance))
}

type Rank = (u8, u16);
type Tables<'a> = [(&'a Path, Vec<u8>)];

fn candidates<'a>(tables: &Tables<'a>, id: u32, lang: &str, icon: bool) -> Vec<(Rank, &'a Path, Value)> {
    let mut found = Vec::new();
    for (path, bytes) in tables {
        let Some(root) = Chunk::new(bytes).filter(|c| c.kind == 2) else { continue };
        let mut pool = None;
        for pkg in root.children() {
            if pkg.kind == 1 { pool = Pool::new(pkg); continue; }
            if pkg.kind != 0x0200 || pkg.header < 284 || uint(pkg.data, 8) != Some(id >> 24) { continue; }
            let Some(pool) = pool else { continue };
            let offset = if pkg.header >= 288 { uint(pkg.data, 284).unwrap_or(0) } else { 0 };
            for ty in pkg.children().filter(|c| c.kind == 0x0201 && c.header >= 40) {
                if u32::from(ty.data[8]).checked_add(offset) != Some((id >> 16) & 255) { continue; }
                let Some(rank) = rank(&ty.data[20..ty.header], lang, icon) else { continue };
                let Some(value) = get_value(ty, id as u16, pool) else { continue };
                if icon && matches!(&value, Value::Text(s) if !(s.ends_with(".webp") || s.ends_with(".png") && !s.ends_with(".9.png"))) { continue; }
                if found.iter().any(|(r, p, v)| *r == rank && *p == *path && *v == value) { continue; }
                let position = found.partition_point(|(r, _, _)| *r >= rank);
                if position < 12 {
                    found.insert(position, (rank, *path, value));
                    found.truncate(12);
                }
            }
        }
    }
    found
}

/// Follow a short chain of string/drawable aliases across splits. Keep a
/// finite work budget even for cyclic or heavily branching resource graphs.
pub(super) fn resolve<'a>(tables: &Tables<'a>, id: u32, lang: &str, icon: bool) -> Vec<(&'a Path, String)> {
    let mut found = Vec::new();
    let mut seen = Vec::new();
    let mut work = vec![(id, (u8::MAX, u16::MAX))];
    while let Some((id, inherited)) = work.pop() {
        if seen.contains(&id) || seen.len() == 8 { continue; }
        seen.push(id);
        let mut next = Vec::new();
        for (rank, path, value) in candidates(tables, id, lang, icon) {
            let score = if inherited.0 == u8::MAX { rank } else { inherited.max(rank) };
            match value {
                Value::Text(s) => found.push((score, path, s)),
                Value::Ref(id) => next.push((id, score)),
            }
        }
        work.extend(next.into_iter().rev());
    }
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    found.into_iter().map(|(_, path, value)| (path, value)).collect()
}
