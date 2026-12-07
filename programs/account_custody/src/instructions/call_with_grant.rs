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

//! Calls an allowed program with a grant vault as signer on behalf of a grantee.

use anchor_lang::prelude::*;

use crate::{
    call::{invoke_as, snapshot, verify},
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Grant},
    vault::grant_vault_seeds,
};

/// Accounts of the `call_with_grant` instruction.
///
/// The remaining accounts are forwarded in order to the target program,
/// keeping their signer and writable flags, with the grant vault as signer.
#[derive(Accounts)]
pub struct CallWithGrant<'info> {
    /// The grantee of the grant.
    pub grantee: Signer<'info>,
    /// The account the grant belongs to.
    #[account(
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The call grant that bounds the call.
    #[account(
        mut,
        has_one = account,
        has_one = grantee @ CustodyError::NotGrantee
    )]
    pub grant: Account<'info, Grant>,
    /// The grant vault of the grant, signer of the call.
    #[account(
        seeds = [GRANT_VAULT_SEED, account.key().as_ref(), &grant.id.to_le_bytes()],
        bump
    )]
    pub grant_vault: SystemAccount<'info>,
    /// CHECK: Any executable program in the grant program list, verified by the constraint.
    #[account(
        executable,
        constraint = grant.programs.contains(&target_program.key()) @ CustodyError::ProgramNotAllowed
    )]
    pub target_program: UncheckedAccount<'info>,
}

/// Calls the target program with `data` and the remaining accounts, signed
/// by the grant vault, then lowers the grant remaining cap by the net
/// outflow of the grant's mint.
///
/// The grant must be live, and it refills with [`Grant::refill`] before the
/// call. After the call the grant vault and its token accounts must pass
/// [`verify`], and a net outflow above zero must be within both caps.
pub fn handle_call_with_grant<'info>(
    ctx: Context<'info, CallWithGrant<'info>>,
    data: Vec<u8>,
) -> Result<()> {
    let accounts = ctx.accounts;
    let now = Clock::get()?.unix_timestamp;
    accounts.grant.check_live(&accounts.account, now)?;
    accounts.grant.refill(now)?;
    let mint = accounts.grant.mint.ok_or(CustodyError::WrongAsset)?;

    let grant_vault = accounts.grant_vault.to_account_info();
    let before = snapshot(&grant_vault, ctx.remaining_accounts);

    let account_key = accounts.account.key();
    let id = accounts.grant.id.to_le_bytes();
    invoke_as(
        accounts.target_program.key(),
        ctx.remaining_accounts,
        data,
        grant_vault.key(),
        &grant_vault_seeds(&account_key, &id, &ctx.bumps.grant_vault),
    )?;

    let outflow = verify(&grant_vault, ctx.remaining_accounts, &before, &mint)?;
    if outflow > 0 {
        let grant = &mut accounts.grant;
        require!(
            outflow <= grant.per_call_cap,
            CustodyError::PerCallCapExceeded
        );
        grant.remaining = grant
            .remaining
            .checked_sub(outflow)
            .ok_or(CustodyError::CapExceeded)?;
    }

    Ok(())
}
