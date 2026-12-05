//! Just enough Protocol Buffers for Anki's newer package format: the
//! settings blobs of note types, fields, templates and decks, the package
//! metadata and the media index. Only varints and length-delimited fields
//! are written; reading skips the other wire types.

use super::ApkgError;

/// One field of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message, in order (repeated fields appear repeatedly).
pub fn fields(mut buf: &[u8]) -> Result<Vec<(u32, Value<'_>)>, ApkgError> {
    let bad = || ApkgError::Malformed("invalid protobuf data".into());
    let mut out = Vec::new();
    while !buf.is_empty() {
        let key = read_varint(&mut buf).ok_or_else(bad)?;
        let number = u32::try_from(key >> 3).map_err(|_| bad())?;
        let skip = |buf: &mut &[u8], n: usize| -> Result<(), ApkgError> {
            *buf = buf.get(n..).ok_or_else(bad)?;
            Ok(())
        };
        match key & 7 {
            0 => out.push((number, Value::Varint(read_varint(&mut buf).ok_or_else(bad)?))),
            1 => skip(&mut buf, 8)?,
            2 => {
                let len = usize::try_from(read_varint(&mut buf).ok_or_else(bad)?).map_err(|_| bad())?;
                let bytes = buf.get(..len).ok_or_else(bad)?;
                out.push((number, Value::Bytes(bytes)));
                skip(&mut buf, len)?;
            }
            5 => skip(&mut buf, 4)?,
            _ => return Err(bad()),
        }
    }
    Ok(out)
}

/// The last value of a varint field, or 0 (protobuf's default).
pub fn varint(fields: &[(u32, Value)], number: u32) -> u64 {
    fields
        .iter()
        .rev()
        .find_map(|(n, v)| match (n == &number, v) {
            (true, Value::Varint(x)) => Some(*x),
            _ => None,
        })
        .unwrap_or(0)
}

/// The last value of a bytes field, or empty.
pub fn bytes<'a>(fields: &[(u32, Value<'a>)], number: u32) -> &'a [u8] {
    fields
        .iter()
        .rev()
        .find_map(|(n, v)| match (n == &number, v) {
            (true, Value::Bytes(b)) => Some(*b),
            _ => None,
        })
        .unwrap_or(&[])
}

/// A string field, or empty.
pub fn string<'a>(fields: &[(u32, Value<'a>)], number: u32) -> Result<&'a str, ApkgError> {
    std::str::from_utf8(bytes(fields, number))
        .map_err(|_| ApkgError::Malformed("invalid UTF-8 in protobuf".into()))
}

fn read_varint(buf: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = buf.split_first()?;
        *buf = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Builds a message. Like protobuf itself, default values (0, empty) are
/// left out.
#[derive(Debug, Default, Clone)]
pub struct Writer(Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn varint(mut self, number: u32, value: u64) -> Self {
        if value != 0 {
            self.key(number, 0);
            self.raw_varint(value);
        }
        self
    }

    pub fn bytes(mut self, number: u32, value: &[u8]) -> Self {
        if !value.is_empty() {
            self.key(number, 2);
            self.raw_varint(value.len() as u64);
            self.0.extend_from_slice(value);
        }
        self
    }

    pub fn string(self, number: u32, value: &str) -> Self {
        self.bytes(number, value.as_bytes())
    }

    /// An embedded message, written even when empty (it may be a oneof).
    pub fn message(mut self, number: u32, message: Writer) -> Self {
        self.key(number, 2);
        self.raw_varint(message.0.len() as u64);
        self.0.extend(message.0);
        self
    }

    /// A packed repeated varint field.
    pub fn packed(self, number: u32, values: impl IntoIterator<Item = u64>) -> Self {
        let mut packed = Writer::new();
        values.into_iter().for_each(|v| packed.raw_varint(v));
        self.bytes(number, &packed.0)
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }

    fn key(&mut self, number: u32, wire_type: u64) {
        self.raw_varint(u64::from(number) << 3 | wire_type);
    }

    fn raw_varint(&mut self, mut value: u64) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            match value {
                0 => return self.0.push(byte),
                _ => self.0.push(byte | 0x80),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let inner = Writer::new().varint(1, 1);
        let message = Writer::new()
            .varint(1, 300)
            .string(3, "css")
            .varint(9, (-5i64) as u64)
            .packed(4, [0, 2])
            .message(8, inner)
            .finish();
        let fields = fields(&message).unwrap();
        assert_eq!(varint(&fields, 1), 300);
        assert_eq!(string(&fields, 3).unwrap(), "css");
        assert_eq!(varint(&fields, 9) as i64, -5);
        assert_eq!(bytes(&fields, 4), [0, 2]);
        assert_eq!(bytes(&fields, 8), [0x08, 0x01]);
        assert_eq!(varint(&fields, 7), 0, "missing fields read as the default");
        assert!(super::fields(&[0x0a, 0x05, 1]).is_err(), "truncated");
    }

    #[test]
    fn matches_what_anki_writes() {
        // PackageMetadata { version: VERSION_LATEST }, and a deck's
        // KindContainer { normal: { config_id: 1 } }, as found in Anki's packages.
        assert_eq!(Writer::new().varint(1, 3).finish(), [0x08, 0x03]);
        assert_eq!(Writer::new().message(1, Writer::new().varint(1, 1)).finish(), [0x0a, 0x02, 0x08, 0x01]);
    }
}
