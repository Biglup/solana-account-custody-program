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

//! Deactivates a stake account of an account vault on behalf of a device.

use anchor_lang::prelude::*;
use anchor_spl::stake::{self, DeactivateStake as StakeDeactivation, Stake, StakeAccount};

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, STAKE_SEED, VAULT_SEED},
    passkey::PasskeyApproval,
    state::CustodyAccount,
    vault::vault_seeds,
};

/// Accounts of the `deactivate_stake` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
#[instruction(index: u32)]
pub struct DeactivateStake<'info> {
    /// A device approving the instruction, or none.
    pub device: Option<Signer<'info>>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account that owns the vault.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// The account vault, staker of the stake account.
    #[account(
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// Stake account `index` of the account.
    #[account(
        mut,
        seeds = [STAKE_SEED, account.key().as_ref(), &index.to_le_bytes()],
        bump
    )]
    pub stake_account: Account<'info, StakeAccount>,
    /// Clock sysvar, read by the stake program.
    pub clock: Sysvar<'info, Clock>,
    /// Stake program, used to deactivate the stake account.
    pub stake_program: Program<'info, Stake>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Deactivates stake account `index`, which the seeds of
/// [`DeactivateStake`] check. Its stake cools down under the stake
/// program's rules, after which [`crate::account_custody::withdraw_stake`]
/// can return it to the vault.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_deactivate_stake(
    ctx: Context<DeactivateStake>,
    _index: u32,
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
    let seeds = vault_seeds(&account_key, &accounts.account.vault_bump);
    let signer = [&seeds[..]];
    let cpi = StakeDeactivation {
        stake: accounts.stake_account.to_account_info(),
        staker: accounts.vault.to_account_info(),
        clock: accounts.clock.to_account_info(),
    };
    stake::deactivate_stake(CpiContext::new_with_signer(Stake::id(), cpi, &signer))
}
