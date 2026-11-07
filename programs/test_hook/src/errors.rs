//! Errors returned by the test transfer hook.

use anchor_lang::prelude::*;

/// Custom errors of the test transfer hook.
#[error_code]
pub enum HookError {
    /// The hook refuses every transfer of this mint.
    #[msg("Transfer rejected by the hook")]
    Rejected,
    /// An arithmetic operation overflowed.
    #[msg("Arithmetic overflow")]
    Overflow,
    /// The authority or the system program is missing from the accounts.
    #[msg("Missing hook accounts")]
    MissingAccounts,
}
