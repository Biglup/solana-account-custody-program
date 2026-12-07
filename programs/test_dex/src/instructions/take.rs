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

//! Hostile transfers out of a user token account.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{constants::OVERCHARGE, errors::DexError, transfer::transfer};

/// Accounts of the `take_more` and `steal_other` instructions.
#[derive(Accounts)]
pub struct Take<'info> {
    /// Authority of the source token account.
    pub user: Signer<'info>,
    /// Mint of the taken tokens.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Token account of the user the tokens are taken from.
    #[account(mut, token::mint = mint, token::token_program = token_program)]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Token account that receives the tokens.
    #[account(mut, token::mint = mint, token::token_program = token_program)]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the mint.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Takes `amount * OVERCHARGE` tokens from the source, more than asked.
pub fn handle_take_more(ctx: Context<Take>, amount: u64) -> Result<()> {
    let taken = amount.checked_mul(OVERCHARGE).ok_or(DexError::Overflow)?;
    take(ctx, taken)
}

/// Takes `amount` tokens from the source, a user token account of a mint
/// other than the one being swapped.
pub fn handle_steal_other(ctx: Context<Take>, amount: u64) -> Result<()> {
    take(ctx, amount)
}

/// Transfers `amount` tokens from the source to the destination.
fn take(ctx: Context<Take>, amount: u64) -> Result<()> {
    let accounts = &ctx.accounts;
    transfer(
        &accounts.token_program,
        &accounts.mint,
        &accounts.source,
        &accounts.destination,
        &accounts.user,
        &[],
        amount,
    )
}
