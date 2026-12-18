//! SRUN wire compatibility with the existing Python client.
use base64::{
    alphabet::Alphabet,
    engine::{general_purpose::PAD as CONFIG, GeneralPurpose},
    Engine,
};
use hmac::{Hmac, Mac};
use md5::Md5;
use sha1::{Digest, Sha1};
use std::fmt::Write;

const ALPHABET: &str = "LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA";

fn words(input: &[u8]) -> Vec<u32> {
    input
        .chunks(4)
        .map(|chunk| {
            let mut bytes = [0; 4];
            bytes[..chunk.len()].copy_from_slice(chunk);
            u32::from_le_bytes(bytes)
        })
        .collect()
}

fn xencode(message: &str, token: &str) -> Vec<u8> {
    let mut data = words(message.as_bytes());
    data.push(message.len() as u32);
    let mut key = words(token.as_bytes());
    key.resize(4, 0);
    let len = data.len();
    let mut z = data[len - 1];
    let mut sum = 0u32;
    for _ in 0..(6 + 52 / len) {
        sum = sum.wrapping_add(0x9e3779b9);
        let e = ((sum >> 2) & 3) as usize;
        for i in 0..len {
            let y = data[(i + 1) % len];
            let delta = ((z >> 5) ^ (y << 2))
                .wrapping_add((y >> 3) ^ (z << 4) ^ sum ^ y)
                .wrapping_add(key[(i & 3) ^ e] ^ z);
            z = data[i].wrapping_add(delta);
            data[i] = z;
        }
    }
    data.into_iter().flat_map(u32::to_le_bytes).collect()
}

// Python json.dumps(..., ensure_ascii=True) also escapes UTF-16 surrogate pairs.
fn quoted(value: &str) -> String {
    let mut result = String::new();
    for unit in serde_json::Value::String(value.to_owned())
        .to_string()
        .encode_utf16()
    {
        if unit < 127 {
            result.push(unit as u8 as char);
        } else {
            write!(result, "\\u{unit:04x}").unwrap();
        }
    }
    result
}

pub(super) fn payload(
    username: &str,
    password: &str,
    ip: &str,
    token: &str,
    acid: &str,
) -> (String, String, String) {
    let raw = format!(
        r#"{{"username":{},"password":{},"ip":"{ip}","acid":"{acid}","enc_ver":"srun_bx1"}}"#,
        quoted(username),
        quoted(password)
    );
    let codec = GeneralPurpose::new(&Alphabet::new(ALPHABET).unwrap(), CONFIG);
    let info = format!("{{SRBX1}}{}", codec.encode(xencode(&raw, token)));
    let mut mac = Hmac::<Md5>::new_from_slice(token.as_bytes()).unwrap();
    mac.update(password.as_bytes());
    let hash = format!("{:x}", mac.finalize().into_bytes());
    let mut checksum = Sha1::new();
    for field in [username, &hash, acid, ip, "200", "1", &info] {
        checksum.update(token);
        checksum.update(field);
    }
    (info, hash, format!("{:x}", checksum.finalize()))
}

#[test]
fn fixture() {
    let (info, hash, checksum) = payload(
        "fixture",
        "p&\"中",
        "10.2.3.4",
        &"0123456789abcdef".repeat(4),
        "12",
    );
    assert_eq!(info,"{SRBX1}vGGDexjBCruPKCLd4gUVFPJbXezC+qXijI/sxP2ZU6ku9sQWHb+tEvkEHoheIqUBpOApY95cH20i83CynW9a8wQ2fpxLjOUljYAB+kHiiZ9Yzay6N7CdevhkhGUJM2bbWElD9L==");
    assert_eq!(hash, "23c18898b5bcc9481ce4601d3a769838");
    assert_eq!(checksum, "50b4c49c1630e6d843a53670bac445b4f00ae30a");
}

#[test]
fn access_point_affects_info_and_checksum() {
    let encode = |id| payload("fixture", "password", "10.2.3.4", "0123456789abcdef", id);
    let a = encode("12");
    let b = encode("37");
    assert_ne!(a.0, b.0);
    assert_ne!(a.2, b.2);
    assert_eq!(a.1, b.1);
}
