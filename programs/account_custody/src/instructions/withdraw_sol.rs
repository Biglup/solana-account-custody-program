//! Moves SOL out of an account vault on behalf of a device.

use anchor_lang::{
    prelude::*,
    system_program::{transfer, Transfer},
};

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
};

/// Accounts of the `withdraw_sol` instruction.
#[derive(Accounts)]
pub struct WithdrawSol<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// The account that owns the vault.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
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
    let vault_seeds: &[&[u8]] = &[
        VAULT_SEED,
        account_key.as_ref(),
        &[ctx.accounts.account.vault_bump],
    ];

    transfer(
        CpiContext::new_with_signer(
            ctx.accounts.system_program.key(),
            Transfer {
                from: ctx.accounts.vault.to_account_info(),
                to: ctx.accounts.destination.to_account_info(),
            },
            &[vault_seeds],
        ),
        amount,
    )
}
