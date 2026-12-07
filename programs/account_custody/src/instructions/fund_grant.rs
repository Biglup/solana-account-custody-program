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

//! Moves SPL Token or Token-2022 tokens from an account vault to the grant
//! vault of one of its grants.

use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED, VAULT_SEED},
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::{CustodyAccount, Grant},
    vault::{transfer_tokens, vault_seeds},
};

/// Accounts of the `fund_grant` instruction.
///
/// For a mint with a transfer hook, the remaining accounts hold the hook
/// program, its validation account and the extra accounts it lists.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
pub struct FundGrant<'info> {
    /// A device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// Pays the rent of the grant vault token account when it is created.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The account the grant belongs to.
    #[account(
        mut,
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
    pub mint: InterfaceAccount<'info, Mint>,
    /// Associated token account of the vault for the mint.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = vault,
        associated_token::token_program = token_program
    )]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Associated token account of the grant vault for the mint, created if missing.
    #[account(
        init_if_needed,
        payer = payer,
        associated_token::mint = mint,
        associated_token::authority = grant_vault,
        associated_token::token_program = token_program
    )]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// SPL Token or Token-2022, the token program of the mint, used for the transfer.
    pub token_program: Interface<'info, TokenInterface>,
    /// Associated token account program, used to create the destination.
    pub associated_token_program: Program<'info, AssociatedToken>,
    /// System program, used to create the destination.
    pub system_program: Program<'info, System>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Transfers `amount` tokens from the vault token account to the grant
/// vault token account.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_fund_grant<'info>(
    ctx: Context<'info, FundGrant<'info>>,
    amount: u64,
    passkeys: Vec<PasskeyApproval>,
) -> Result<()> {
    let accounts = &mut *ctx.accounts;
    approve(
        &mut accounts.account,
        &[
            &accounts.device,
            &accounts.second_device,
            &accounts.third_device,
        ],
        &accounts.instructions_sysvar,
        &passkeys,
        Quorum::Threshold,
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
