//! Moves SPL tokens out of an account vault on behalf of a grantee.

use anchor_lang::prelude::*;
use anchor_spl::token::{Mint, Token, TokenAccount};

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `spend_token` instruction.
#[derive(Accounts)]
pub struct SpendToken<'info> {
    /// The grantee of the grant.
    pub grantee: Signer<'info>,
    /// The account that owns the vault.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault, authority of the source token account.
    #[account(
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// The token transfer grant spent from, for this mint.
    #[account(
        mut,
        has_one = account,
        has_one = grantee @ CustodyError::NotGrantee,
        constraint = grant.programs.is_empty() @ CustodyError::CallGrantCannotTransfer,
        constraint = grant.mint == Some(mint.key()) @ CustodyError::WrongAsset
    )]
    pub grant: Account<'info, Grant>,
    /// Mint of the spent token.
    pub mint: Account<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault
    )]
    pub source: Account<'info, TokenAccount>,
    /// Token account of the same mint. Its owner is the recipient.
    #[account(
        mut,
        constraint = destination.mint == mint.key() @ CustodyError::WrongMint
    )]
    pub destination: Account<'info, TokenAccount>,
    /// SPL Token program, used for the transfer.
    pub token_program: Program<'info, Token>,
}

/// Lowers the grant remaining cap by `amount` and transfers `amount` tokens
/// from the vault token account to the destination.
pub fn handle_spend_token(ctx: Context<SpendToken>, amount: u64) -> Result<()> {
    ctx.accounts.grant.spend(
        &ctx.accounts.account,
        Clock::get()?.unix_timestamp,
        amount,
        &ctx.accounts.destination.owner,
    )?;

    let account_key = ctx.accounts.account.key();
    transfer_tokens(
        &ctx.accounts.mint,
        &ctx.accounts.source,
        &ctx.accounts.destination,
        &ctx.accounts.vault,
        &vault_seeds(&account_key, &ctx.accounts.account.vault_bump),
        amount,
    )
}
