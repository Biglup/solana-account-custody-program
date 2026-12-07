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

//! Issues a grant that lets an agent key spend from an account vault.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, GRANT_SEED},
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::{CustodyAccount, Grant},
};

/// Terms of a new grant.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct IssueGrantParams {
    /// Key allowed to spend under the grant.
    pub grantee: Pubkey,
    /// Mint of the granted SPL token, or `None` for SOL.
    pub mint: Option<Pubkey>,
    /// Maximum amount a single spend can move.
    pub per_call_cap: u64,
    /// Total amount the grant allows to spend, or per period when `period`
    /// is above zero.
    pub cap: u64,
    /// Seconds after which the remaining cap refills to `cap`. Zero never
    /// refills.
    pub period: i64,
    /// Unix timestamp after which the grant can no longer be spent.
    pub expires_at: i64,
    /// Allowed recipients. Empty allows any recipient. Must be empty when
    /// `programs` is not.
    pub recipients: Vec<Pubkey>,
    /// Programs the grantee may call with the grant vault as signer. Empty
    /// makes a transfer grant, which allows no calls.
    pub programs: Vec<Pubkey>,
}

/// Accounts of the `issue_grant` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
pub struct IssueGrant<'info> {
    /// A device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// Pays the rent of the new grant. May differ from the device.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The account the grant spends from.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The new grant, at the account's next grant id.
    #[account(
        init,
        payer = payer,
        space = 8 + Grant::INIT_SPACE,
        seeds = [GRANT_SEED, account.key().as_ref(), &account.next_grant_id.to_le_bytes()],
        bump
    )]
    pub grant: Account<'info, Grant>,
    /// System program, used to create the grant.
    pub system_program: Program<'info, System>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Creates the grant under the current generation with its full cap
/// remaining and its first period starting now.
///
/// The terms must pass [`Grant::check_terms`]. `passkeys` holds the passkey
/// approvals, empty when none.
pub fn handle_issue_grant(
    ctx: Context<IssueGrant>,
    params: IssueGrantParams,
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
    let now = Clock::get()?.unix_timestamp;
    let account = &mut accounts.account;
    let grant = Grant {
        account: account.key(),
        id: account.next_grant_id,
        grantee: params.grantee,
        generation: account.generation,
        mint: params.mint,
        per_call_cap: params.per_call_cap,
        cap: params.cap,
        remaining: params.cap,
        period: params.period,
        last_reset: now,
        expires_at: params.expires_at,
        recipients: params.recipients,
        programs: params.programs,
        bump: ctx.bumps.grant,
    };
    grant.check_terms(now)?;
    accounts.grant.set_inner(grant);
    account.next_grant_id = account
        .next_grant_id
        .checked_add(1)
        .ok_or(CustodyError::Overflow)?;

    Ok(())
}
