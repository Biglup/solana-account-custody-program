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

//! Moves SOL out of an account vault on behalf of a device.

use anchor_lang::prelude::*;

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, VAULT_SEED},
    passkey::PasskeyApproval,
    state::CustodyAccount,
    vault::{transfer_sol, vault_seeds},
};

/// Accounts of the `withdraw_sol` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
pub struct WithdrawSol<'info> {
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
    /// The account vault the SOL leaves from.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// CHECK: Any address chosen by the device receives the SOL.
    #[account(mut)]
    pub destination: UncheckedAccount<'info>,
    /// System program, used for the transfer.
    pub system_program: Program<'info, System>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Transfers `amount` lamports from the vault to the destination.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_withdraw_sol(
    ctx: Context<WithdrawSol>,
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
    transfer_sol(
        &accounts.vault,
        &accounts.destination,
        &vault_seeds(&account_key, &accounts.account.vault_bump),
        amount,
    )
}
