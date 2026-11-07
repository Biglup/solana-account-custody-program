//! Moves SOL out of an account vault on behalf of a grantee.

use anchor_lang::{
    prelude::*,
    system_program::{transfer, Transfer},
};

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
};

/// Accounts of the `spend_sol` instruction.
#[derive(Accounts)]
pub struct SpendSol<'info> {
    /// The grantee of the grant.
    pub grantee: Signer<'info>,
    /// The account that owns the vault.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault the SOL leaves from.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// The SOL grant spent from.
    #[account(
        mut,
        has_one = account,
        has_one = grantee @ CustodyError::NotGrantee,
        constraint = grant.mint.is_none() @ CustodyError::WrongAsset
    )]
    pub grant: Account<'info, Grant>,
    /// System account that receives the SOL.
    #[account(mut)]
    pub destination: SystemAccount<'info>,
    /// System program, used for the transfer.
    pub system_program: Program<'info, System>,
}

/// Lowers the grant remaining cap by `amount` and transfers `amount`
/// lamports from the vault to the destination.
pub fn handle_spend_sol(ctx: Context<SpendSol>, amount: u64) -> Result<()> {
    ctx.accounts.grant.spend(
        &ctx.accounts.account,
        Clock::get()?.unix_timestamp,
        amount,
        &ctx.accounts.destination.key(),
    )?;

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
