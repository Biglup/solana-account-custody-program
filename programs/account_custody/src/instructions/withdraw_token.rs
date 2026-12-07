//! Moves SPL tokens out of an account vault on behalf of a device.

use anchor_lang::prelude::*;
use anchor_spl::token::{Mint, Token, TokenAccount};

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `withdraw_token` instruction.
#[derive(Accounts)]
pub struct WithdrawToken<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// The account that owns the vault.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault, authority of the source token account.
    #[account(
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// Mint of the withdrawn token.
    pub mint: Account<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault
    )]
    pub source: Account<'info, TokenAccount>,
    /// Any token account of the same mint, chosen by the device.
    #[account(
        mut,
        constraint = destination.mint == mint.key() @ CustodyError::WrongMint
    )]
    pub destination: Account<'info, TokenAccount>,
    /// SPL Token program, used for the transfer.
    pub token_program: Program<'info, Token>,
}

/// Transfers `amount` tokens from the vault token account to the destination.
pub fn handle_withdraw_token(ctx: Context<WithdrawToken>, amount: u64) -> Result<()> {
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
