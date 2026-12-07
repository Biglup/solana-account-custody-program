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

//! Calls any program with a grant vault as signer on behalf of a device.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    call::invoke_as,
    constants::{ACCOUNT_SEED, GRANT_VAULT_SEED},
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::CustodyAccount,
    vault::grant_vault_seeds,
};

/// Accounts of the `device_call` instruction.
///
/// The remaining accounts are forwarded in order to the target program,
/// keeping their signer and writable flags, with the grant vault as signer.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
#[instruction(grant_id: u64)]
pub struct DeviceCall<'info> {
    /// A device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account the grant vault belongs to.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The grant vault of grant `grant_id`, signer of the call.
    #[account(
        seeds = [GRANT_VAULT_SEED, account.key().as_ref(), &grant_id.to_le_bytes()],
        bump
    )]
    pub grant_vault: SystemAccount<'info>,
    /// CHECK: Any executable program chosen by the device, except this
    /// program.
    #[account(
        executable,
        constraint = target_program.key() != crate::ID @ CustodyError::CallToSelf
    )]
    pub target_program: UncheckedAccount<'info>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Calls the target program with `data` and the remaining accounts, signed
/// by the grant vault of grant `grant_id`. No cap applies.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_device_call<'info>(
    ctx: Context<'info, DeviceCall<'info>>,
    grant_id: u64,
    data: Vec<u8>,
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
    let id = grant_id.to_le_bytes();
    invoke_as(
        accounts.target_program.key(),
        ctx.remaining_accounts,
        data,
        accounts.grant_vault.key(),
        &grant_vault_seeds(&account_key, &id, &ctx.bumps.grant_vault),
    )
}
