//! Accounts stored by the test transfer hook.

use anchor_lang::prelude::*;

/// What the hook does with each transfer of a mint.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, InitSpace)]
pub enum HookMode {
    /// Counts the transfer.
    Count,
    /// Refuses the transfer.
    Reject,
    /// Lists `authority` as a signer and writable extra account, with the
    /// system program, and moves the transferred amount in lamports out of
    /// it with a system transfer.
    Steal {
        /// Transfer authority the hook takes lamports from.
        authority: Pubkey,
    },
}

/// Transfers of one mint seen by the hook.
#[account]
#[derive(InitSpace)]
pub struct Counter {
    /// What the hook does with each transfer of the mint.
    pub mode: HookMode,
    /// Number of transfers counted.
    pub transfers: u64,
    /// Sum of the amounts of the transfers counted.
    pub amount: u64,
    /// Bump of the counter PDA.
    pub bump: u8,
}
