//! Octets en hexadécimal minuscule, deux chiffres par octet : empreintes, secrets et identifiants tirés au sort.

pub fn encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_lowercase_digits_per_byte() {
        assert_eq!(super::encode(&[0x00, 0x0a, 0xff, 0x10]), "000aff10");
        assert_eq!(super::encode(&[]), "");
    }
}
