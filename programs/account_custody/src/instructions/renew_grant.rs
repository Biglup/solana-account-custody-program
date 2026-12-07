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

//! Renews a grant in place with new caps, period, expiry, recipients and
//! programs.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::ACCOUNT_SEED,
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::{CustodyAccount, Grant},
};

/// New terms of a renewed grant. The grantee and the mint never change.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct RenewGrantParams {
    /// Maximum amount a single spend can move.
    pub per_call_cap: u64,
    /// Total amount the grant allows to spend from the renewal on, or per
    /// period when `period` is above zero.
    pub cap: u64,
    /// Seconds after which the remaining cap refills to `cap`. Zero never
    /// refills.
    pub period: i64,
    /// Unix timestamp after which the grant can no longer be spent.
    pub expires_at: i64,
    /// Allowed recipients. Empty allows any recipient. Must be empty when
    /// `programs` is not.
    pub recipients: Vec<Pubkey>,
    /// Programs the grantee may call with the grant vault as signer. Must be
    /// empty for a transfer grant and non empty for a call grant.
    pub programs: Vec<Pubkey>,
}

/// Accounts of the `renew_grant` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
pub struct RenewGrant<'info> {
    /// A device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account the grant belongs to.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The grant to renew, live and possibly expired.
    #[account(
        mut,
        has_one = account,
        constraint = grant.generation == account.generation @ CustodyError::GrantDead
    )]
    pub grant: Account<'info, Grant>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Replaces the grant's caps, period, expiry, recipients and programs, sets
/// its remaining cap to the new cap and starts a new period now.
///
/// The grant keeps its id, grantee, mint and generation, and stays a
/// transfer grant or a call grant. The new terms must pass
/// [`Grant::check_terms`]. `passkeys` holds the passkey approvals, empty
/// when none.
pub fn handle_renew_grant(
    ctx: Context<RenewGrant>,
    params: RenewGrantParams,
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
    let grant = &mut accounts.grant;
    require!(
        params.programs.is_empty() == grant.programs.is_empty(),
        CustodyError::GrantKindChanged
    );
    grant.per_call_cap = params.per_call_cap;
    grant.cap = params.cap;
    grant.remaining = params.cap;
    grant.period = params.period;
    grant.last_reset = now;
    grant.expires_at = params.expires_at;
    grant.recipients = params.recipients;
    grant.programs = params.programs;
    grant.check_terms(now)
}
