use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::ports::{CoreError, CoreResult};

pub fn sha256_file(path: &Path) -> CoreResult<String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| CoreError::InvalidInput(format!("cannot open file for hashing: {e}")))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|e| CoreError::InvalidInput(format!("read error during hashing: {e}")))?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
