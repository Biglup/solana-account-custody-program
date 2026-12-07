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

//! Replaces the devices of an account.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::ACCOUNT_SEED,
    passkey::PasskeyApproval,
    state::{CustodyAccount, Device},
};

/// Accounts of the `set_devices` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
pub struct SetDevices<'info> {
    /// A current device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account whose devices are replaced.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Replaces the device list with `devices` and the threshold with
/// `threshold`.
///
/// The new list and threshold must pass
/// [`CustodyAccount::validate_devices`]. Removed devices lose their
/// authority at once. `passkeys` holds the passkey approvals, empty when
/// none.
pub fn handle_set_devices(
    ctx: Context<SetDevices>,
    devices: Vec<Device>,
    threshold: u8,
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
    CustodyAccount::validate_devices(&devices, threshold)?;
    let account = &mut accounts.account;
    account.devices = devices;
    account.threshold = threshold;
    Ok(())
}
