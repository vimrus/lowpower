const KEY: &[u8] = b"growthing-api-key-obfuscation-v1";

pub fn encrypt(plaintext: &str) -> String {
    let obfuscated: Vec<u8> = plaintext
        .as_bytes()
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    base64_encode(&obfuscated)
}

pub fn decrypt(encoded: &str) -> Result<String, String> {
    let bytes = base64_decode(encoded).map_err(|e| format!("base64 decode: {e}"))?;
    let plaintext: Vec<u8> = bytes
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    String::from_utf8(plaintext).map_err(|e| format!("utf8 decode: {e}"))
}

fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn base64_decode(encoded: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| format!("{e}"))
}
