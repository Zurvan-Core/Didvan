pub mod activation;
pub mod archive;
pub mod bundle;
pub mod journal;
pub mod ledgers;

use didvan_db::SecretVault;
use std::{env, fs, path::Path};

pub type Result<T> = std::result::Result<T, &'static str>;
pub trait Safe<T> {
    fn safe(self) -> Result<T>;
}
impl<T, E> Safe<T> for std::result::Result<T, E> {
    fn safe(self) -> Result<T> {
        self.map_err(|_| "storage")
    }
}

pub fn vault() -> Result<SecretVault> {
    let key = env::var("DIDVAN_MASTER_KEY").map_err(|_| "master_key")?;
    if key.len() < 32 || key == "didvan-dev-master-key-change-me" {
        return Err("master_key");
    }
    SecretVault::from_passphrase(&key, b"didvan-vault-v1!").safe()
}

pub fn directory(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).safe()
}
