//! Seeds and bounds shared by the program and its clients.

/// Seed prefix of the account PDA, followed by the owner key.
pub const ACCOUNT_SEED: &[u8] = b"account";

/// Seed prefix of the vault PDA, followed by the account key.
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed prefix of a grant PDA, followed by the account key and the little endian grant id.
pub const GRANT_SEED: &[u8] = b"grant";

/// Maximum number of device keys an account can hold.
pub const MAX_DEVICES: usize = 8;

/// Maximum number of allowed recipients a grant can list.
pub const MAX_RECIPIENTS: usize = 8;
