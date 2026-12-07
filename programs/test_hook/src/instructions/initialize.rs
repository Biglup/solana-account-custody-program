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

//! Sets up the hook for one mint.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::Mint;
use spl_tlv_account_resolution::{
    account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
};
use spl_transfer_hook_interface::instruction::ExecuteInstruction;

use crate::{
    constants::{COUNTER_SEED, EXTRA_ACCOUNT_METAS_SEED},
    state::{Counter, HookMode},
};

/// Accounts of the `initialize` instruction.
#[derive(Accounts)]
#[instruction(mode: HookMode)]
pub struct Initialize<'info> {
    /// Pays the rent of the validation account and the counter.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// Token-2022 mint whose transfer hook is this program.
    pub mint: InterfaceAccount<'info, Mint>,
    /// CHECK: Validation account of the mint, verified by its seeds. Holds the extra account list written here.
    #[account(
        init,
        payer = payer,
        space = ExtraAccountMetaList::size_of(extra_accounts(&mode)?.len())?,
        seeds = [EXTRA_ACCOUNT_METAS_SEED, mint.key().as_ref()],
        bump
    )]
    pub extra_account_metas: UncheckedAccount<'info>,
    /// Counter of the mint.
    #[account(
        init,
        payer = payer,
        space = 8 + Counter::INIT_SPACE,
        seeds = [COUNTER_SEED, mint.key().as_ref()],
        bump
    )]
    pub counter: Account<'info, Counter>,
    /// System program, used to create both accounts.
    pub system_program: Program<'info, System>,
}

/// Writes the extra accounts of `execute` for `mode` to the validation
/// account, and sets the counter of the mint to `mode`.
pub fn handle_initialize(ctx: Context<Initialize>, mode: HookMode) -> Result<()> {
    ExtraAccountMetaList::init::<ExecuteInstruction>(
        &mut ctx.accounts.extra_account_metas.try_borrow_mut_data()?,
        &extra_accounts(&mode)?,
    )?;

    ctx.accounts.counter.set_inner(Counter {
        mode,
        transfers: 0,
        amount: 0,
        bump: ctx.bumps.counter,
    });
    Ok(())
}

/// Returns the extra accounts of `execute` for `mode`: the counter of the
/// mint, writable, then for [`HookMode::Steal`] its authority as a signer
/// and writable, and the system program.
fn extra_accounts(mode: &HookMode) -> Result<Vec<ExtraAccountMeta>> {
    let counter = ExtraAccountMeta::new_with_seeds(
        &[
            Seed::Literal {
                bytes: COUNTER_SEED.to_vec(),
            },
            Seed::AccountKey { index: 1 },
        ],
        false,
        true,
    )?;
    let mut accounts = vec![counter];
    if let HookMode::Steal { authority } = mode {
        accounts.extend([
            ExtraAccountMeta::new_with_pubkey(authority, true, true)?,
            ExtraAccountMeta::new_with_pubkey(&System::id(), false, false)?,
        ]);
    }
    Ok(accounts)
}
