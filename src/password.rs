use anyhow::Result;
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};

/// Dummy Argon2id hash used to equalize login latency when a username does not exist
/// (prevents timing-based username enumeration).
const DUMMY_ARGON2_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQxMjM0NTY3OA$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";

/// Hash a plaintext password with Argon2id (synchronous — use `hash_async` inside Tokio handlers).
pub fn hash(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("Hash error: {}", e))?
        .to_string();
    Ok(hash)
}

/// Verify a plaintext password against an Argon2 hash string (synchronous — use `verify_async` inside Tokio handlers).
pub fn verify(password: &str, hash: &str) -> bool {
    let parsed = match PasswordHash::new(hash) {
        Ok(h) => h,
        Err(_) => return false,
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Non-blocking Argon2id hash executed on Tokio's blocking thread pool.
pub async fn hash_async(password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || hash(&password))
        .await
        .map_err(|e| anyhow::anyhow!("Password hash task failed: {}", e))?
}

/// Non-blocking Argon2id verify executed on Tokio's blocking thread pool.
pub async fn verify_async(password: String, password_hash: String) -> bool {
    tokio::task::spawn_blocking(move || verify(&password, &password_hash))
        .await
        .unwrap_or(false)
}

/// Runs a dummy Argon2id verification on the blocking thread pool so invalid usernames
/// take the same time as invalid passwords.
pub async fn verify_dummy_async(password: String) {
    let _ = tokio::task::spawn_blocking(move || {
        let _ = verify(&password, DUMMY_ARGON2_HASH);
    })
    .await;
}
