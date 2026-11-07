//! Moves tokens from an account vault to the grant vault of one of its grants.

use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{Mint, Token, TokenAccount},
};

use crate::{
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `fund_grant` instruction.
#[derive(Accounts)]
pub struct FundGrant<'info> {
    /// A device of the account.
    pub device: Signer<'info>,
    /// Pays the rent of the grant vault token account when it is created.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The account the grant belongs to.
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
    /// The call grant funded, for this mint.
    #[account(
        has_one = account,
        constraint = !grant.programs.is_empty() @ CustodyError::NotCallGrant,
        constraint = grant.mint == Some(mint.key()) @ CustodyError::WrongAsset
    )]
    pub grant: Account<'info, Grant>,
    /// The grant vault of the grant, authority of the destination token account.
    #[account(
        seeds = [GRANT_VAULT_SEED, account.key().as_ref(), &grant.id.to_le_bytes()],
        bump
    )]
    pub grant_vault: SystemAccount<'info>,
    /// Mint of the grant.
    pub mint: Account<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault
    )]
    pub source: Account<'info, TokenAccount>,
    /// Associated token account of the grant vault for the mint, created if missing.
    #[account(
        init_if_needed,
        payer = payer,
        associated_token::mint = mint,
        associated_token::authority = grant_vault
    )]
    pub destination: Account<'info, TokenAccount>,
    /// SPL Token program, used for the transfer.
    pub token_program: Program<'info, Token>,
    /// Associated token account program, used to create the destination.
    pub associated_token_program: Program<'info, AssociatedToken>,
    /// System program, used to create the destination.
    pub system_program: Program<'info, System>,
}

/// Transfers `amount` tokens from the vault token account to the grant
/// vault token account.
pub fn handle_fund_grant(ctx: Context<FundGrant>, amount: u64) -> Result<()> {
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
