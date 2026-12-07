//! Moves the funds of a grant vault back to its account vault.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
    vault::{close_token_account, grant_vault_seeds, transfer_sol, transfer_tokens},
};

/// Accounts of the `sweep_grant_vault` instruction.
///
/// For a mint with a transfer hook, the remaining accounts hold the hook
/// program, its validation account and the extra accounts it lists.
#[derive(Accounts)]
#[instruction(grant_id: u64)]
pub struct SweepGrantVault<'info> {
    /// Any one device of the account, whatever the threshold.
    pub device: Signer<'info>,
    /// The account the grant vault belongs to.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault, receives the tokens, the rent and the lamports.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// The grant vault of grant `grant_id`, live, dead or closed.
    #[account(
        mut,
        seeds = [GRANT_VAULT_SEED, account.key().as_ref(), &grant_id.to_le_bytes()],
        bump
    )]
    pub grant_vault: SystemAccount<'info>,
    /// Mint of the swept tokens.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Token account of the grant vault for the mint, emptied and closed.
    #[account(
        mut,
        token::mint = mint,
        token::authority = grant_vault,
        token::token_program = token_program
    )]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault,
        associated_token::token_program = token_program
    )]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// SPL Token or Token-2022, the token program of the mint, used for the
    /// transfer and the close.
    pub token_program: Interface<'info, TokenInterface>,
    /// System program, used for the lamport transfer.
    pub system_program: Program<'info, System>,
}

/// Transfers the whole balance of the grant vault token account to the
/// vault token account, closes the grant vault token account with its rent
/// going to the vault, then transfers every lamport of the grant vault to
/// the vault.
///
/// For a mint with a transfer fee, the vault receives the balance less the
/// fee, and the close fails while the source holds withheld fees.
pub fn handle_sweep_grant_vault<'info>(
    ctx: Context<'info, SweepGrantVault<'info>>,
    grant_id: u64,
) -> Result<()> {
    let accounts = &ctx.accounts;
    let account_key = accounts.account.key();
    let id = grant_id.to_le_bytes();
    let seeds = grant_vault_seeds(&account_key, &id, &ctx.bumps.grant_vault);

    transfer_tokens(
        &accounts.token_program,
        &accounts.mint,
        &accounts.source,
        &accounts.destination,
        &accounts.grant_vault,
        &seeds,
        ctx.remaining_accounts,
        accounts.source.amount,
    )?;
    close_token_account(
        &accounts.token_program,
        &accounts.source,
        &accounts.vault,
        &accounts.grant_vault,
        &seeds,
    )?;

    let lamports = accounts.grant_vault.lamports();
    if lamports > 0 {
        transfer_sol(&accounts.grant_vault, &accounts.vault, &seeds, lamports)?;
    }
    Ok(())
}
