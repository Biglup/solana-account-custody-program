//! Revokes every grant of an account at once.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::ACCOUNT_SEED,
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::CustodyAccount,
};

/// Accounts of the `revoke_all_grants` instruction.
///
/// The device signer and the passkey approvals must give one device
/// approval, as checked by [`approve`].
#[derive(Accounts)]
pub struct RevokeAllGrants<'info> {
    /// A device approving the instruction, or none. Any one device
    /// approval is enough, whatever the threshold.
    pub device: Option<Signer<'info>>,
    /// The account whose grants are revoked.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Raises the account generation, so every grant issued before is dead.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_revoke_all_grants(
    ctx: Context<RevokeAllGrants>,
    passkeys: Vec<PasskeyApproval>,
) -> Result<()> {
    let accounts = &mut *ctx.accounts;
    approve(
        &mut accounts.account,
        &[&accounts.device],
        &accounts.instructions_sysvar,
        &passkeys,
        Quorum::One,
    )?;
    let account = &mut accounts.account;
    account.generation = account
        .generation
        .checked_add(1)
        .ok_or(CustodyError::Overflow)?;
    Ok(())
}
