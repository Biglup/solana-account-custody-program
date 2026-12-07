//! Smart accounts for AI agents.
//!
//! Each user owns one permanent account: a vault address that anyone can
//! deposit SOL or SPL tokens to, controlled by up to [`MAX_DEVICES`] device
//! keys with full authority. Devices issue grants that let agent keys move
//! one asset out of the vault within a per call cap, a remaining cap, an
//! expiry and an optional recipient list.

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;
pub mod vault;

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

    /// Replaces the account's device list with `devices`. Any device may sign.
    pub fn set_devices(ctx: Context<SetDevices>, devices: Vec<Pubkey>) -> Result<()> {
        instructions::set_devices::handle_set_devices(ctx, devices)
    }

    /// Transfers `amount` lamports from the vault to any address. Any device may sign.
    pub fn withdraw_sol(ctx: Context<WithdrawSol>, amount: u64) -> Result<()> {
        instructions::withdraw_sol::handle_withdraw_sol(ctx, amount)
    }

    /// Transfers `amount` tokens from the vault token account to any token
    /// account of the same mint. Any device may sign.
    pub fn withdraw_token(ctx: Context<WithdrawToken>, amount: u64) -> Result<()> {
        instructions::withdraw_token::handle_withdraw_token(ctx, amount)
    }

    /// Issues a grant that lets `params.grantee` spend one asset from the
    /// vault. Any device may sign.
    pub fn issue_grant(ctx: Context<IssueGrant>, params: IssueGrantParams) -> Result<()> {
        instructions::issue_grant::handle_issue_grant(ctx, params)
    }

    /// Closes a grant of the account, live or dead, and returns its rent to
    /// the vault. Any device may sign.
    pub fn close_grant(ctx: Context<CloseGrant>) -> Result<()> {
        instructions::close_grant::handle_close_grant(ctx)
    }

    /// Revokes every grant of the account by raising its generation. Any
    /// device may sign.
    pub fn revoke_all_grants(ctx: Context<RevokeAllGrants>) -> Result<()> {
        instructions::revoke_all_grants::handle_revoke_all_grants(ctx)
    }

    /// Transfers `amount` lamports from the vault to a system account under a
    /// SOL grant. Only the grantee may sign.
    pub fn spend_sol(ctx: Context<SpendSol>, amount: u64) -> Result<()> {
        instructions::spend_sol::handle_spend_sol(ctx, amount)
    }

    /// Transfers `amount` tokens from the vault token account to a token
    /// account of the same mint under a token grant. Only the grantee may sign.
    pub fn spend_token(ctx: Context<SpendToken>, amount: u64) -> Result<()> {
        instructions::spend_token::handle_spend_token(ctx, amount)
    }
}
