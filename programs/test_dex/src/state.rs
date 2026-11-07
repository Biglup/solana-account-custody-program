//! Accounts stored by the test exchange.

use anchor_lang::prelude::*;

/// Tokens of one mint that one owner has deposited into the pool.
#[account]
#[derive(InitSpace)]
pub struct Position {
    /// Amount the owner can withdraw.
    pub amount: u64,
    /// Bump of the position PDA.
    pub bump: u8,
}
