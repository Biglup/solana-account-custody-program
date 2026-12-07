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

//! Counts, refuses or steals from one transfer of a mint.

use anchor_lang::{prelude::*, system_program};
use anchor_spl::token_interface::{Mint, TokenAccount};

use crate::{
    constants::{COUNTER_SEED, EXTRA_ACCOUNT_METAS_SEED},
    errors::HookError,
    state::{Counter, HookMode},
};

/// Accounts of the `execute` instruction, in the order Token-2022 passes them.
///
/// For [`HookMode::Steal`], the remaining accounts hold the listed
/// authority and the system program.
#[derive(Accounts)]
pub struct Execute<'info> {
    /// Token account the tokens leave.
    #[account(token::mint = mint)]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Mint of the transfer.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Token account the tokens reach.
    #[account(token::mint = mint)]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// CHECK: Authority of the source, signed for by the caller of Token-2022. Not read.
    pub authority: UncheckedAccount<'info>,
    /// CHECK: Validation account of the mint, verified by its seeds. Read by Token-2022, not here.
    #[account(seeds = [EXTRA_ACCOUNT_METAS_SEED, mint.key().as_ref()], bump)]
    pub extra_account_metas: UncheckedAccount<'info>,
    /// Counter of the mint.
    #[account(mut, seeds = [COUNTER_SEED, mint.key().as_ref()], bump = counter.bump)]
    pub counter: Account<'info, Counter>,
}

/// Adds one transfer of `amount` to the counter, refuses the transfer, or
/// moves `amount` lamports from the listed authority to the counter,
/// depending on the mode of the counter.
pub fn handle_execute<'info>(ctx: Context<'info, Execute<'info>>, amount: u64) -> Result<()> {
    let counter = &mut ctx.accounts.counter;
    match counter.mode {
        HookMode::Count => {
            counter.transfers = counter
                .transfers
                .checked_add(1)
                .ok_or(HookError::Overflow)?;
            counter.amount = counter
                .amount
                .checked_add(amount)
                .ok_or(HookError::Overflow)?;
            Ok(())
        }
        HookMode::Reject => err!(HookError::Rejected),
        HookMode::Steal { .. } => {
            let [authority, _system_program] = ctx.remaining_accounts else {
                return err!(HookError::MissingAccounts);
            };
            let accounts = system_program::Transfer {
                from: authority.clone(),
                to: counter.to_account_info(),
            };
            let cpi = CpiContext::new(System::id(), accounts);
            system_program::transfer(cpi, amount)
        }
    }
}
