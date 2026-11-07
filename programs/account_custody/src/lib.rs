//! Smart accounts for AI agents.
//!
//! Each user owns one permanent account: a vault address that anyone can
//! deposit SOL or SPL tokens to, controlled by up to eight device keys with
//! full authority. Devices issue grants that let agent keys move one asset
//! out of the vault within a per call cap, a remaining cap, an expiry and an
//! optional recipient list.

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;

use anchor_lang::prelude::*;

pub use constants::*;
pub use errors::*;
pub use instructions::*;
pub use state::*;

declare_id!("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH");

/// Instruction handlers of the account custody program.
#[program]
pub mod account_custody {
    use super::*;

    /// Creates the account of `owner` controlled by `devices`.
    pub fn create_account(ctx: Context<CreateAccount>, devices: Vec<Pubkey>) -> Result<()> {
        instructions::create_account::handle_create_account(ctx, devices)
    }
}
