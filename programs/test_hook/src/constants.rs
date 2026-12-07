//! Seeds of the test transfer hook.

/// Seed prefix of the validation account of a mint, followed by the mint
/// key, as the transfer hook interface defines it.
pub const EXTRA_ACCOUNT_METAS_SEED: &[u8] = b"extra-account-metas";

/// Seed prefix of the counter of a mint, followed by the mint key.
pub const COUNTER_SEED: &[u8] = b"counter";
