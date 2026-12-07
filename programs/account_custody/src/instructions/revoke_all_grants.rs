//! Revokes every grant of an account at once.

use anchor_lang::prelude::*;

use crate::{constants::ACCOUNT_SEED, errors::CustodyError, state::CustodyAccount};

/// Accounts of the `revoke_all_grants` instruction.
#[derive(Accounts)]
pub struct RevokeAllGrants<'info> {
    /// Any one device of the account, whatever the threshold.
    pub device: Signer<'info>,
    /// The account whose grants are revoked.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
}

/// Raises the account generation, so every grant issued before is dead.
pub fn handle_revoke_all_grants(ctx: Context<RevokeAllGrants>) -> Result<()> {
    let account = &mut ctx.accounts.account;
    account.generation = account
        .generation
        .checked_add(1)
        .ok_or(CustodyError::Overflow)?;
    Ok(())
}
