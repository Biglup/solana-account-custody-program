//! Moves SPL Token or Token-2022 tokens out of an account vault on behalf of a device.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{
    approval::approvers,
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::CustodyAccount,
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `withdraw_token` instruction.
///
/// For a mint with a transfer hook, the remaining accounts hold the hook
/// program, its validation account and the extra accounts it lists.
///
/// The device, the second device and the third device must include the
/// account's threshold of distinct devices.
#[derive(Accounts)]
pub struct WithdrawToken<'info> {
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
    /// The account vault, authority of the source token account.
    #[account(
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// Mint of the withdrawn token.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault,
        associated_token::token_program = token_program
    )]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Any token account of the same mint, chosen by the device.
    #[account(
        mut,
        constraint = destination.mint == mint.key() @ CustodyError::WrongMint
    )]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// SPL Token or Token-2022, the token program of the mint, used for the transfer.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Transfers `amount` tokens from the vault token account to the destination.
pub fn handle_withdraw_token<'info>(
    ctx: Context<'info, WithdrawToken<'info>>,
    amount: u64,
) -> Result<()> {
    let accounts = &ctx.accounts;
    let account_key = accounts.account.key();
    transfer_tokens(
        &accounts.token_program,
        &accounts.mint,
        &accounts.source,
        &accounts.destination,
        &accounts.vault,
        &vault_seeds(&account_key, &accounts.account.vault_bump),
        ctx.remaining_accounts,
        amount,
    )
}
