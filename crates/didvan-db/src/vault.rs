use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rand::RngCore;
use thiserror::Error;
use zeroize::ZeroizeOnDrop;

const VAULT_PREFIX: &str = "v1:";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("key derivation failed")]
    KeyDerivation,
    #[error("encryption failed")]
    Encrypt,
    #[error("decryption failed")]
    Decrypt,
    #[error("invalid ciphertext envelope")]
    InvalidFormat,
}

#[derive(ZeroizeOnDrop)]
pub struct SecretVault {
    key: [u8; KEY_LEN],
}

impl std::fmt::Debug for SecretVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretVault").finish_non_exhaustive()
    }
}

impl SecretVault {
    pub fn pair_token(&self, profile: &[u8; 32]) -> Result<String, VaultError> {
        use hmac::{Hmac, Mac};
        let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(&self.key)
            .map_err(|_| VaultError::KeyDerivation)?;
        mac.update(b"didvan/xhttp-pair/v1");
        mac.update(profile);
        Ok(format!("{:x}", mac.finalize().into_bytes()))
    }

    pub fn from_raw_key(key: [u8; KEY_LEN]) -> Self {
        Self { key }
    }

    pub fn from_passphrase(passphrase: &str, salt: &[u8]) -> Result<Self, VaultError> {
        let mut key = [0u8; KEY_LEN];
        Argon2::default()
            .hash_password_into(passphrase.as_bytes(), salt, &mut key)
            .map_err(|_| VaultError::KeyDerivation)?;
        Ok(Self { key })
    }

    pub fn generate_random() -> Self {
        let mut key = [0u8; KEY_LEN];
        rand::thread_rng().fill_bytes(&mut key);
        Self { key }
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<String, VaultError> {
        self.encrypt_bytes(plaintext.as_bytes())
    }

    pub fn encrypt_bytes(&self, plaintext: &[u8]) -> Result<String, VaultError> {
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(|_| VaultError::Encrypt)?;
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| VaultError::Encrypt)?;
        let encoded_nonce = STANDARD.encode(nonce_bytes);
        let encoded_ct = STANDARD.encode(ciphertext);
        Ok(format!("{VAULT_PREFIX}{encoded_nonce}:{encoded_ct}"))
    }

    pub fn decrypt(&self, envelope: &str) -> Result<String, VaultError> {
        String::from_utf8(self.decrypt_bytes(envelope)?).map_err(|_| VaultError::Decrypt)
    }

    pub fn decrypt_bytes(&self, envelope: &str) -> Result<Vec<u8>, VaultError> {
        let stripped = envelope
            .strip_prefix(VAULT_PREFIX)
            .ok_or(VaultError::InvalidFormat)?;
        let (encoded_nonce, encoded_ct) =
            stripped.split_once(':').ok_or(VaultError::InvalidFormat)?;
        let nonce_bytes = STANDARD
            .decode(encoded_nonce)
            .map_err(|_| VaultError::InvalidFormat)?;
        if nonce_bytes.len() != NONCE_LEN {
            return Err(VaultError::InvalidFormat);
        }
        let ciphertext = STANDARD
            .decode(encoded_ct)
            .map_err(|_| VaultError::InvalidFormat)?;
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(|_| VaultError::Decrypt)?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        cipher
            .decrypt(nonce, ciphertext.as_ref())
            .map_err(|_| VaultError::Decrypt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_tamper_detection() -> Result<(), VaultError> {
        let vault = SecretVault::from_passphrase("didvan-master-key", b"didvan-salt-0001")?;
        let encrypted = vault.encrypt("super-secret-reality-key")?;
        assert!(encrypted.starts_with(VAULT_PREFIX));
        let decrypted = vault.decrypt(&encrypted)?;
        assert_eq!(decrypted, "super-secret-reality-key");

        let other = SecretVault::from_passphrase("wrong-passphrase", b"didvan-salt-0001")?;
        assert!(other.decrypt(&encrypted).is_err());

        let tampered = format!("{encrypted}x");
        assert!(vault.decrypt(&tampered).is_err());
        Ok(())
    }
}
