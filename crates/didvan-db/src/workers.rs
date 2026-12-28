use crate::{Database, DbError, SecretVault};

impl Database {
    pub async fn worker_control(&self, vault: &SecretVault) -> Result<Option<String>, DbError> {
        let row: Option<String> =
            sqlx::query_scalar("SELECT encrypted FROM worker_control WHERE id=1")
                .fetch_optional(self.pool())
                .await?;
        Ok(row.map(|v| vault.decrypt(&v)).transpose()?)
    }

    pub async fn set_worker_control(
        &self,
        vault: &SecretVault,
        value: &str,
    ) -> Result<(), DbError> {
        sqlx::query("INSERT INTO worker_control(id,encrypted) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET encrypted=excluded.encrypted")
            .bind(vault.encrypt(value)?).execute(self.pool()).await?;
        Ok(())
    }
}
