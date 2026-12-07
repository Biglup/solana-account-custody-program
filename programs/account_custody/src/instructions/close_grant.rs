//! Closes a grant, revoking it if live, and returns its rent to the vault.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, VAULT_SEED},
    passkey::PasskeyApproval,
    state::{CustodyAccount, Grant},
};

/// Accounts of the `close_grant` instruction.
///
/// The device signer and the passkey approvals must give one device
/// approval, as checked by [`approve`].
#[derive(Accounts)]
pub struct CloseGrant<'info> {
    /// A device approving the instruction, or none. Any one device
    /// approval is enough, whatever the threshold.
    pub device: Option<Signer<'info>>,
    /// The account the grant belongs to.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault, receives the grant rent.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// The grant to close, live or dead.
    #[account(mut, has_one = account, close = vault)]
    pub grant: Account<'info, Grant>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Closes the grant. Its rent moves to the vault.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_close_grant(ctx: Context<CloseGrant>, passkeys: Vec<PasskeyApproval>) -> Result<()> {
    let accounts = &mut *ctx.accounts;
    approve(
        &mut accounts.account,
        &[&accounts.device],
        &accounts.instructions_sysvar,
        &passkeys,
        Quorum::One,
    )
}
