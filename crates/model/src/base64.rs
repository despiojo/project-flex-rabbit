/// Decodes standard (RFC 4648) base64, with optional `=` padding.
pub(crate) fn decode(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut data = input;
    let mut padding = 0;
    while padding < 2 && data.last() == Some(&b'=') {
        data = &data[..data.len() - 1];
        padding += 1;
    }
    if data.len() % 4 == 1 || (padding > 0 && !(data.len() + padding).is_multiple_of(4)) {
        return Err("invalid base64 length or padding".to_owned());
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + 2);
    for chunk in data.chunks(4) {
        let mut acc = 0u32;
        for &byte in chunk {
            acc = (acc << 6) | u32::from(sextet(byte)?);
        }
        match chunk.len() {
            4 => out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]),
            3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
            _ => out.push((acc >> 4) as u8),
        }
    }
    Ok(out)
}

fn sextet(byte: u8) -> Result<u8, String> {
    match byte {
        b'A'..=b'Z' => Ok(byte - b'A'),
        b'a'..=b'z' => Ok(byte - b'a' + 26),
        b'0'..=b'9' => Ok(byte - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(format!("invalid base64 character 0x{byte:02x}")),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes_padded_and_unpadded() {
        assert_eq!(decode(b"TWFu").unwrap(), b"Man");
        assert_eq!(decode(b"TWE=").unwrap(), b"Ma");
        assert_eq!(decode(b"TWE").unwrap(), b"Ma");
        assert_eq!(decode(b"TQ==").unwrap(), b"M");
        assert_eq!(decode(b"").unwrap(), b"");
        assert!(decode(b"TWFuT").is_err());
        assert!(decode(b"TW=u").is_err());
        assert!(decode(b"TQ=").is_err());
    }
}
