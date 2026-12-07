//
// Copyright 2026 IOG.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Moves SPL Token or Token-2022 tokens out of an account vault on behalf of a grantee.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `spend_token` instruction.
///
/// For a mint with a transfer hook, the remaining accounts hold the hook
/// program, its validation account and the extra accounts it lists.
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
    pub mint: InterfaceAccount<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault,
        associated_token::token_program = token_program
    )]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Token account of the same mint. Its owner is the recipient.
    #[account(
        mut,
        constraint = destination.mint == mint.key() @ CustodyError::WrongMint
    )]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// SPL Token or Token-2022, the token program of the mint, used for the transfer.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Lowers the grant remaining cap by `amount` and transfers `amount` tokens
/// from the vault token account to the destination.
///
/// For a mint with a transfer fee, `amount` is what leaves the vault and
/// counts against the caps. The destination receives `amount` less the fee.
pub fn handle_spend_token<'info>(
    ctx: Context<'info, SpendToken<'info>>,
    amount: u64,
) -> Result<()> {
    let accounts = ctx.accounts;
    accounts.grant.spend(
        &accounts.account,
        Clock::get()?.unix_timestamp,
        amount,
        &accounts.destination.owner,
    )?;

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
