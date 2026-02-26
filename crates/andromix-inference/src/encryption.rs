use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

pub struct EncryptionWorker {
    cipher: Aes256Gcm,
}

impl EncryptionWorker {
    /// Initialize with a 32-byte key (AES-256)
    pub fn new(key: &[u8; 32]) -> Self {
        let cipher = Aes256Gcm::new(key.into());
        Self { cipher }
    }

    /// Decrypts an encrypted safetensors file directly into a byte buffer in RAM.
    /// This prevents raw weights from touching the disk.
    pub fn decrypt_to_memory<P: AsRef<Path>>(&self, path: P) -> Result<Vec<u8>> {
        let encrypted_data = fs::read(path).context("Failed to read encrypted model file")?;

        // Protocol: first 12 bytes are the nonce, rest is ciphertext
        if encrypted_data.len() < 12 {
            anyhow::bail!("Invalid encrypted file: too short");
        }

        let (nonce_bytes, ciphertext) = encrypted_data.split_at(12);
        let nonce = Nonce::from_slice(nonce_bytes);

        let decrypted_data = self
            .cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| anyhow::anyhow!("Decryption failed: {}", e))?;

        Ok(decrypted_data)
    }

    /// Helper to encrypt a raw model file (for initial setup/ingestion)
    pub fn encrypt_file<P: AsRef<Path>>(&self, input_path: P, output_path: P) -> Result<()> {
        use rand::RngCore;

        let raw_data = fs::read(input_path).context("Failed to read raw model file")?;

        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);

        let ciphertext = self
            .cipher
            .encrypt(nonce, raw_data.as_slice())
            .map_err(|e| anyhow::anyhow!("Encryption failed: {}", e))?;

        let mut output_data = Vec::with_capacity(nonce_bytes.len() + ciphertext.len());
        output_data.extend_from_slice(&nonce_bytes);
        output_data.extend_from_slice(&ciphertext);

        fs::write(output_path, output_data).context("Failed to write encrypted model file")?;
        Ok(())
    }
}
