//! Closes a grant, revoking it if live, and returns its rent to the vault.

use anchor_lang::prelude::*;

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
};

/// Accounts of the `close_grant` instruction.
#[derive(Accounts)]
pub struct CloseGrant<'info> {
    /// Any one device of the account, whatever the threshold.
    pub device: Signer<'info>,
    /// The account the grant belongs to.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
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
}

/// Closes the grant. Its rent moves to the vault.
pub fn handle_close_grant(_ctx: Context<CloseGrant>) -> Result<()> {
    Ok(())
}
