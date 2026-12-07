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

//! Stakes SOL of an account vault on behalf of a device.

use anchor_lang::{
    prelude::*,
    solana_program::program::{invoke, invoke_signed},
    system_program::{self, Allocate, Assign, CreateAccount},
};
use anchor_spl::stake::Stake;
use solana_sdk_ids::sysvar::stake_history;
use solana_stake_interface::{
    instruction::{delegate_stake, initialize},
    state::{Authorized, Lockup, StakeStateV2},
};

use crate::{
    approval::{approve, Quorum},
    constants::{ACCOUNT_SEED, STAKE_CONFIG, STAKE_SEED, VAULT_SEED},
    errors::CustodyError,
    passkey::PasskeyApproval,
    state::CustodyAccount,
    vault::{stake_seeds, transfer_sol, vault_seeds},
};

/// Accounts of the `stake_sol` instruction.
///
/// The device signers and the passkey approvals must give the account's
/// threshold of distinct devices, as checked by [`approve`].
#[derive(Accounts)]
#[instruction(index: u32)]
pub struct StakeSol<'info> {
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
    /// The account vault, which funds the stake account and becomes its
    /// staker and withdrawer.
    #[account(
        mut,
        seeds = [VAULT_SEED, account.key().as_ref()],
        bump = account.vault_bump
    )]
    pub vault: SystemAccount<'info>,
    /// CHECK: Stake account `index` of the account, created here. Lamports
    /// already at the address are kept; the system program refuses an
    /// address that holds data or is owned by another program.
    #[account(
        mut,
        seeds = [STAKE_SEED, account.key().as_ref(), &index.to_le_bytes()],
        bump
    )]
    pub stake_account: UncheckedAccount<'info>,
    /// CHECK: The vote account the stake is delegated to, checked by the
    /// stake program.
    pub vote_account: UncheckedAccount<'info>,
    /// Rent sysvar, read by the stake program.
    pub rent: Sysvar<'info, Rent>,
    /// Clock sysvar, read by the stake program.
    pub clock: Sysvar<'info, Clock>,
    /// CHECK: The stake history sysvar, read by the stake program.
    #[account(address = stake_history::ID)]
    pub stake_history: UncheckedAccount<'info>,
    /// CHECK: The stake config account, passed on to the stake program.
    #[account(address = STAKE_CONFIG)]
    pub stake_config: UncheckedAccount<'info>,
    /// Stake program, used to initialize and delegate the stake account.
    pub stake_program: Program<'info, Stake>,
    /// System program, used to create the stake account.
    pub system_program: Program<'info, System>,
    /// CHECK: The instructions sysvar, read to verify passkey approvals.
    #[account(address = solana_instructions_sysvar::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
}

/// Creates stake account `index` holding `amount` lamports plus its rent
/// exempt reserve, with the vault as staker and withdrawer and no lockup,
/// and delegates `amount` to the vote account.
///
/// The vault pays what the address lacks of `amount` plus the reserve.
/// Lamports someone already sent to the address stay in the stake account,
/// so a prefunded address does not block its index.
///
/// `passkeys` holds the passkey approvals, empty when none.
pub fn handle_stake_sol(
    ctx: Context<StakeSol>,
    index: u32,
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
    let index = index.to_le_bytes();
    let vault_seeds = vault_seeds(&account_key, &accounts.account.vault_bump);
    let stake_seeds = stake_seeds(&account_key, &index, &ctx.bumps.stake_account);

    let space = StakeStateV2::size_of();
    let required = accounts
        .rent
        .minimum_balance(space)
        .checked_add(amount)
        .ok_or(CustodyError::Overflow)?;
    let stake_info = accounts.stake_account.to_account_info();
    let current = stake_info.lamports();
    if current == 0 {
        let create = CreateAccount {
            from: accounts.vault.to_account_info(),
            to: stake_info,
        };
        let signers = [&vault_seeds[..], &stake_seeds[..]];
        system_program::create_account(
            CpiContext::new_with_signer(System::id(), create, &signers),
            required,
            space as u64,
            &Stake::id(),
        )?;
    } else {
        transfer_sol(
            &accounts.vault,
            &stake_info,
            &vault_seeds,
            required.saturating_sub(current),
        )?;
        let stake_signer = [&stake_seeds[..]];
        let allocate = Allocate {
            account_to_allocate: stake_info.clone(),
        };
        system_program::allocate(
            CpiContext::new_with_signer(System::id(), allocate, &stake_signer),
            space as u64,
        )?;
        let assign = Assign {
            account_to_assign: stake_info,
        };
        system_program::assign(
            CpiContext::new_with_signer(System::id(), assign, &stake_signer),
            &Stake::id(),
        )?;
    }

    let vault = accounts.vault.key();
    let stake = accounts.stake_account.key();
    let authorized = Authorized {
        staker: vault,
        withdrawer: vault,
    };
    invoke(
        &initialize(&stake, &authorized, &Lockup::default()),
        &[
            accounts.stake_account.to_account_info(),
            accounts.rent.to_account_info(),
        ],
    )?;
    invoke_signed(
        &delegate_stake(&stake, &vault, &accounts.vote_account.key()),
        &[
            accounts.stake_account.to_account_info(),
            accounts.vote_account.to_account_info(),
            accounts.clock.to_account_info(),
            accounts.stake_history.to_account_info(),
            accounts.stake_config.to_account_info(),
            accounts.vault.to_account_info(),
        ],
        &[&vault_seeds],
    )
    .map_err(Into::into)
}
