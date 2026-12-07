//! Calls any program with a grant vault as signer on behalf of a device.

use anchor_lang::prelude::*;

use crate::{
    call::invoke_as,
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
    vault::grant_vault_seeds,
};

/// Accounts of the `device_call` instruction.
///
/// The remaining accounts are forwarded in order to the target program,
/// keeping their signer and writable flags, with the grant vault as signer.
#[derive(Accounts)]
#[instruction(grant_id: u64)]
pub struct DeviceCall<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// The account the grant vault belongs to.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The grant vault of grant `grant_id`, signer of the call.
    #[account(
        seeds = [GRANT_VAULT_SEED, account.key().as_ref(), &grant_id.to_le_bytes()],
        bump
    )]
    pub grant_vault: SystemAccount<'info>,
    /// CHECK: Any executable program chosen by the device.
    #[account(executable)]
    pub target_program: UncheckedAccount<'info>,
}

/// Calls the target program with `data` and the remaining accounts, signed
/// by the grant vault of grant `grant_id`. No cap applies.
pub fn handle_device_call<'info>(
    ctx: Context<'info, DeviceCall<'info>>,
    grant_id: u64,
    data: Vec<u8>,
) -> Result<()> {
    let account_key = ctx.accounts.account.key();
    let id = grant_id.to_le_bytes();
    invoke_as(
        ctx.accounts.target_program.key(),
        ctx.remaining_accounts,
        data,
        ctx.accounts.grant_vault.key(),
        &grant_vault_seeds(&account_key, &id, &ctx.bumps.grant_vault),
    )
}
