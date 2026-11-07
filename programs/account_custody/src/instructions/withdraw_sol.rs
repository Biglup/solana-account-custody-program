//! Moves SOL out of an account vault on behalf of a device.

use anchor_lang::prelude::*;

use crate::{
    approval::approvers,
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
    vault::{transfer_sol, vault_seeds},
};

/// Accounts of the `withdraw_sol` instruction.
///
/// The device, the second device and the third device must include the
/// account's threshold of distinct devices.
#[derive(Accounts)]
pub struct WithdrawSol<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account that owns the vault.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice,
        constraint = account.is_approved(&approvers(&device, &second_device, &third_device)) @ CustodyError::NotEnoughApprovals
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault the SOL leaves from.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// CHECK: Any address chosen by the device receives the SOL.
    #[account(mut)]
    pub destination: UncheckedAccount<'info>,
    /// System program, used for the transfer.
    pub system_program: Program<'info, System>,
}

/// Transfers `amount` lamports from the vault to the destination.
pub fn handle_withdraw_sol(ctx: Context<WithdrawSol>, amount: u64) -> Result<()> {
    let account_key = ctx.accounts.account.key();
    transfer_sol(
        &ctx.accounts.vault,
        &ctx.accounts.destination,
        &vault_seeds(&account_key, &ctx.accounts.account.vault_bump),
        amount,
    )
}
