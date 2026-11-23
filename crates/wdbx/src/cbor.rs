//! Deterministic Canonical CBOR profile (`cbor-profile-v1`, RFC 8949 §4.2).
//!
//! Profile rules:
//! 1. Integers use shortest possible CBOR argument encoding.
//! 2. Floats reject NaN/Infinity, normalize `-0.0` -> `+0.0`, and encode as deterministic 64-bit IEEE 754 (`0xfb`).
//! 3. Definite-length encoding only for bytes, text, arrays, and maps.
//! 4. Map keys are sorted in bytewise lexicographical order of their deterministic CBOR encodings (RFC 8949 §4.2.1).
//! 5. Duplicate canonical map keys are rejected.
//! 6. CBOR tags are encoded with minimal tag number and canonical inner value.

use crate::error::{Result, WdbxError};
use ciborium::Value;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CANONICAL_PROFILE_ID: &str = "cbor-profile-v1";

pub fn to_canonical_value<T: Serialize>(v: &T) -> Result<Value> {
    Value::serialized(v).map_err(|e| WdbxError::Cbor(e.to_string()))
}

pub fn from_canonical_bytes<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T> {
    validate_canonical_cbor(bytes)?;
    ciborium::from_reader(bytes).map_err(|e| WdbxError::Cbor(e.to_string()))
}

pub fn validate_canonical_cbor(bytes: &[u8]) -> Result<Value> {
    let mut cursor = std::io::Cursor::new(bytes);
    let val: Value =
        ciborium::from_reader(&mut cursor).map_err(|e| WdbxError::Cbor(e.to_string()))?;
    if cursor.position() as usize != bytes.len() {
        return Err(WdbxError::Cbor("trailing bytes after CBOR value".into()));
    }
    let canonical = encode_value(&val)?;
    if canonical != bytes {
        return Err(WdbxError::Cbor(
            "input bytes are not in cbor-profile-v1 canonical form".into(),
        ));
    }
    Ok(val)
}

pub fn to_canonical_bytes<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    let val = to_canonical_value(v)?;
    encode_value(&val)
}

pub fn encode_value(val: &Value) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    write_canonical_value(val, &mut out)?;
    Ok(out)
}

fn write_canonical_value(val: &Value, out: &mut Vec<u8>) -> Result<()> {
    match val {
        Value::Integer(int) => {
            let raw: i128 = (*int).into();
            if raw >= 0 {
                let u = u64::try_from(raw)
                    .map_err(|_| WdbxError::Cbor("integer exceeds u64 range".into()))?;
                write_major_u64(0, u, out);
            } else {
                let neg = (-1i128)
                    .checked_sub(raw)
                    .ok_or_else(|| WdbxError::Cbor("integer underflow".into()))?;
                let u = u64::try_from(neg)
                    .map_err(|_| WdbxError::Cbor("negative integer exceeds nint64 range".into()))?;
                write_major_u64(1, u, out);
            }
        }
        Value::Bytes(b) => {
            write_major_u64(2, b.len() as u64, out);
            out.extend_from_slice(b);
        }
        Value::Text(s) => {
            let bytes = s.as_bytes();
            write_major_u64(3, bytes.len() as u64, out);
            out.extend_from_slice(bytes);
        }
        Value::Array(arr) => {
            write_major_u64(4, arr.len() as u64, out);
            for item in arr {
                write_canonical_value(item, out)?;
            }
        }
        Value::Map(entries) => {
            let mut encoded: Vec<(Vec<u8>, Vec<u8>)> = Vec::with_capacity(entries.len());
            for (k, v) in entries {
                let kb = encode_value(k)?;
                let vb = encode_value(v)?;
                encoded.push((kb, vb));
            }
            encoded.sort_by(|a, b| a.0.cmp(&b.0));
            for pair in encoded.windows(2) {
                if pair[0].0 == pair[1].0 {
                    return Err(WdbxError::Cbor(
                        "duplicate map key in canonical CBOR".into(),
                    ));
                }
            }
            write_major_u64(5, encoded.len() as u64, out);
            for (kb, vb) in encoded {
                out.extend_from_slice(&kb);
                out.extend_from_slice(&vb);
            }
        }
        Value::Tag(tag, inner) => {
            write_major_u64(6, *tag, out);
            write_canonical_value(inner, out)?;
        }
        Value::Bool(false) => out.push(0xf4),
        Value::Bool(true) => out.push(0xf5),
        Value::Null => out.push(0xf6),
        Value::Float(f) => {
            if !f.is_finite() {
                return Err(WdbxError::Cbor(
                    "NaN and Infinity are forbidden in cbor-profile-v1".into(),
                ));
            }
            let norm = if *f == 0.0 { 0.0f64 } else { *f };
            out.push(0xfb);
            out.extend_from_slice(&norm.to_bits().to_be_bytes());
        }
        _ => {
            return Err(WdbxError::Cbor("unsupported CBOR variant".into()));
        }
    }
    Ok(())
}

fn write_major_u64(major: u8, val: u64, out: &mut Vec<u8>) {
    let prefix = major << 5;
    if val < 24 {
        out.push(prefix | (val as u8));
    } else if val <= u8::MAX as u64 {
        out.push(prefix | 24);
        out.push(val as u8);
    } else if val <= u16::MAX as u64 {
        out.push(prefix | 25);
        out.extend_from_slice(&(val as u16).to_be_bytes());
    } else if val <= u32::MAX as u64 {
        out.push(prefix | 26);
        out.extend_from_slice(&(val as u32).to_be_bytes());
    } else {
        out.push(prefix | 27);
        out.extend_from_slice(&val.to_be_bytes());
    }
}

/// Computes `d_t = SHA256(CanonicalCBOR(header, payload, sort(parent_hashes)))`.
pub fn commitment_digest<H: Serialize, P: Serialize>(
    header: &H,
    payload: &P,
    parent_hashes: &[[u8; 32]],
) -> Result<(Vec<u8>, [u8; 32])> {
    let mut sorted_parents = parent_hashes.to_vec();
    sorted_parents.sort_unstable();
    let parents_val = Value::Array(
        sorted_parents
            .into_iter()
            .map(|h| Value::Bytes(h.to_vec()))
            .collect(),
    );
    let tuple = Value::Array(vec![
        to_canonical_value(header)?,
        to_canonical_value(payload)?,
        parents_val,
    ]);
    let canonical = encode_value(&tuple)?;
    let digest: [u8; 32] = Sha256::digest(&canonical).into();
    Ok((canonical, digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_map_sorts_bytewise_and_rejects_dups() {
        // Key "b" (0x61 0x62), key "aa" (0x62 0x61 0x61), key 10 (0x0a)
        // Bytewise order: 0x0a < 0x61,0x62 < 0x62,0x61,0x61
        let m1 = Value::Map(vec![
            (Value::Text("aa".into()), Value::Integer(1.into())),
            (Value::Text("b".into()), Value::Integer(2.into())),
            (Value::Integer(10.into()), Value::Integer(3.into())),
        ]);
        let m2 = Value::Map(vec![
            (Value::Integer(10.into()), Value::Integer(3.into())),
            (Value::Text("b".into()), Value::Integer(2.into())),
            (Value::Text("aa".into()), Value::Integer(1.into())),
        ]);
        let b1 = encode_value(&m1).unwrap();
        let b2 = encode_value(&m2).unwrap();
        assert_eq!(b1, b2);
        // Expected hex: a3 0a 03 61 62 02 62 61 61 01
        assert_eq!(hex::encode(&b1), "a30a0361620262616101");

        let dup = Value::Map(vec![
            (Value::Text("x".into()), Value::Integer(1.into())),
            (Value::Text("x".into()), Value::Integer(2.into())),
        ]);
        assert!(encode_value(&dup).is_err());
    }

    #[test]
    fn normalizes_negative_zero_and_rejects_nan() {
        let neg_zero = encode_value(&Value::Float(-0.0)).unwrap();
        let pos_zero = encode_value(&Value::Float(0.0)).unwrap();
        assert_eq!(neg_zero, pos_zero);
        assert!(encode_value(&Value::Float(f64::NAN)).is_err());
        assert!(encode_value(&Value::Float(f64::INFINITY)).is_err());
    }

    #[test]
    fn parent_hash_sorting_is_order_invariant() {
        let p1 = [0xaa; 32];
        let p2 = [0x11; 32];
        let (c1, d1) = commitment_digest(&"hdr", &"pay", &[p1, p2]).unwrap();
        let (c2, d2) = commitment_digest(&"hdr", &"pay", &[p2, p1]).unwrap();
        assert_eq!(c1, c2);
        assert_eq!(d1, d2);
    }

    #[test]
    fn from_canonical_bytes_rejects_non_canonical_and_malformed_inputs() {
        use std::collections::BTreeMap;

        // Duplicate map keys: {"x": 1, "x": 2}
        let dup_map = hex::decode("a2617801617802").unwrap();
        assert!(from_canonical_bytes::<BTreeMap<String, i32>>(&dup_map).is_err());
        assert!(from_canonical_bytes::<Value>(&dup_map).is_err());

        // Unsorted map keys: {"b": 1, "a": 2}
        let unsorted_map = hex::decode("a2616201616102").unwrap();
        assert!(from_canonical_bytes::<BTreeMap<String, i32>>(&unsorted_map).is_err());

        // NaN and Infinity floats
        let nan_bytes = hex::decode("fb7ff8000000000000").unwrap();
        let inf_bytes = hex::decode("fb7ff0000000000000").unwrap();
        assert!(from_canonical_bytes::<f64>(&nan_bytes).is_err());
        assert!(from_canonical_bytes::<f64>(&inf_bytes).is_err());

        // Negative zero float (-0.0)
        let neg_zero_bytes = hex::decode("fb8000000000000000").unwrap();
        assert!(from_canonical_bytes::<f64>(&neg_zero_bytes).is_err());

        // Non-canonical integer encoding (1 encoded as 18 01 instead of 01)
        let non_canon_int = hex::decode("1801").unwrap();
        assert!(from_canonical_bytes::<u64>(&non_canon_int).is_err());

        // Trailing bytes after valid CBOR item
        let trailing = hex::decode("01ff").unwrap();
        assert!(from_canonical_bytes::<u64>(&trailing).is_err());

        // Valid canonical integer & map still succeed
        assert_eq!(from_canonical_bytes::<u64>(&[0x01]).unwrap(), 1);
        let mut expected = BTreeMap::new();
        expected.insert("a".to_string(), 2);
        expected.insert("b".to_string(), 1);
        let canon_map = to_canonical_bytes(&expected).unwrap();
        assert_eq!(
            from_canonical_bytes::<BTreeMap<String, i32>>(&canon_map).unwrap(),
            expected
        );
    }
}
