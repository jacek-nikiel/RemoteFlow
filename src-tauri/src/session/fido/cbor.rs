//! The small part of CBOR (RFC 8949) that CTAP2 uses: unsigned / negative integers, byte and
//! text strings, arrays, maps and booleans. Definite lengths only (CTAP2 canonical form).

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    Map(BTreeMap<Key, Value>),
    Bool(bool),
    Null,
}

/// Map keys: CTAP2 uses integers (command parameters) and text ("id", "type", "up" …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Int(i64),
    Text(String),
}

// Canonical CTAP2 order: lower major type first (unsigned, negative, text), then shorter
// encodings, then bytewise
impl Ord for Key {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let enc = |k: &Key| {
            let mut v = Vec::new();
            match k {
                Key::Int(i) => encode_into(&Value::Int(*i), &mut v),
                Key::Text(t) => encode_into(&Value::Text(t.clone()), &mut v),
            }
            v
        };
        let (a, b) = (enc(self), enc(other));
        (a[0] >> 5).cmp(&(b[0] >> 5)).then(a.len().cmp(&b.len())).then(a.cmp(&b))
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Value {
    pub fn map<K: Into<Key>>(entries: Vec<(K, Value)>) -> Value {
        Value::Map(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
    pub fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }
    pub fn get(&self, key: impl Into<Key>) -> Option<&Value> {
        match self {
            Value::Map(m) => m.get(&key.into()),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
}

impl From<i64> for Key {
    fn from(i: i64) -> Self {
        Key::Int(i)
    }
}
impl From<&str> for Key {
    fn from(s: &str) -> Self {
        Key::Text(s.to_string())
    }
}

fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend_from_slice(&[m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            out.push(m | 27);
            out.extend_from_slice(&n.to_be_bytes());
        }
    }
}

fn encode_into(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Int(i) if *i >= 0 => head(0, *i as u64, out),
        Value::Int(i) => head(1, (-1 - *i) as u64, out),
        Value::Bytes(b) => {
            head(2, b.len() as u64, out);
            out.extend_from_slice(b);
        }
        Value::Text(t) => {
            head(3, t.len() as u64, out);
            out.extend_from_slice(t.as_bytes());
        }
        Value::Array(a) => {
            head(4, a.len() as u64, out);
            a.iter().for_each(|x| encode_into(x, out));
        }
        Value::Map(m) => {
            head(5, m.len() as u64, out);
            for (k, v) in m {
                match k {
                    Key::Int(i) => encode_into(&Value::Int(*i), out),
                    Key::Text(t) => encode_into(&Value::Text(t.clone()), out),
                }
                encode_into(v, out);
            }
        }
        Value::Bool(false) => out.push(0xf4),
        Value::Bool(true) => out.push(0xf5),
        Value::Null => out.push(0xf6),
    }
}

pub fn encode(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(v, &mut out);
    out
}

/// Decodes one value; the rest of the input is ignored.
pub fn decode(data: &[u8]) -> Result<Value, String> {
    let mut pos = 0;
    decode_at(data, &mut pos, 0)
}

fn decode_at(data: &[u8], pos: &mut usize, depth: u32) -> Result<Value, String> {
    if depth > 16 {
        return Err("CBOR: nested too deep".into());
    }
    let byte = *data.get(*pos).ok_or("CBOR: truncated")?;
    *pos += 1;
    let major = byte >> 5;
    let info = byte & 0x1f;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let s = data.get(*pos..*pos + n).ok_or("CBOR: truncated")?;
        *pos += n;
        Ok(s)
    };
    if major == 7 {
        return match info {
            20 => Ok(Value::Bool(false)),
            21 => Ok(Value::Bool(true)),
            22 | 23 => Ok(Value::Null),
            _ => Err("CBOR: unsupported simple value".into()),
        };
    }
    let n: u64 = match info {
        0..=23 => info as u64,
        24 => take(1)?[0] as u64,
        25 => u16::from_be_bytes(take(2)?.try_into().unwrap()) as u64,
        26 => u32::from_be_bytes(take(4)?.try_into().unwrap()) as u64,
        27 => u64::from_be_bytes(take(8)?.try_into().unwrap()),
        _ => return Err("CBOR: indefinite length".into()),
    };
    let len = |n: u64| -> Result<usize, String> {
        if n > data.len() as u64 {
            Err("CBOR: length".into())
        } else {
            Ok(n as usize)
        }
    };
    Ok(match major {
        0 => Value::Int(i64::try_from(n).map_err(|_| "CBOR: integer")?),
        1 => Value::Int(-1 - i64::try_from(n).map_err(|_| "CBOR: integer")?),
        2 => Value::Bytes(take(len(n)?)?.to_vec()),
        3 => Value::Text(String::from_utf8(take(len(n)?)?.to_vec()).map_err(|_| "CBOR: text")?),
        4 => {
            let mut a = Vec::new();
            for _ in 0..len(n)? {
                a.push(decode_at(data, pos, depth + 1)?);
            }
            Value::Array(a)
        }
        5 => {
            let mut m = BTreeMap::new();
            for _ in 0..len(n)? {
                let k = match decode_at(data, pos, depth + 1)? {
                    Value::Int(i) => Key::Int(i),
                    Value::Text(t) => Key::Text(t),
                    _ => return Err("CBOR: map key".into()),
                };
                let v = decode_at(data, pos, depth + 1)?;
                m.insert(k, v);
            }
            Value::Map(m)
        }
        6 => decode_at(data, pos, depth + 1)?, // tag – the tagged value itself
        _ => return Err("CBOR: unsupported".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_canonical_order() {
        let v = Value::map(vec![
            (Key::Text("up".into()), Value::Bool(true)),
            (Key::Int(2), Value::Bytes(vec![1, 2, 3])),
            (Key::Int(-1), Value::Int(-25)),
            (Key::Int(1), Value::text("ssh:")),
            (Key::Int(300), Value::Array(vec![Value::Int(1000), Value::Null])),
        ]);
        let bytes = encode(&v);
        // unsigned keys first (1, 2, 300), then -1, then the text key
        assert_eq!(&bytes[..2], &[0xa5, 0x01]);
        assert_eq!(decode(&bytes).unwrap(), v);
        assert_eq!(encode(&Value::Int(-1)), vec![0x20]);
        assert_eq!(encode(&Value::Int(24)), vec![0x18, 24]);
        assert!(decode(&[0x5a, 0xff, 0xff, 0xff, 0xff]).is_err());
    }
}
