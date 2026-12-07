//! Errors returned by the test exchange.

use anchor_lang::prelude::*;

/// Custom errors of the test exchange.
#[error_code]
pub enum DexError {
    /// The swap would pay less than the minimum output.
    #[msg("Output is below the minimum")]
    SlippageExceeded,
    /// An arithmetic operation overflowed.
    #[msg("Arithmetic overflow")]
    Overflow,
    /// The withdrawal exceeds the position.
    #[msg("Position is too small")]
    PositionTooSmall,
}
