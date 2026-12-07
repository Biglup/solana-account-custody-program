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

//! Honest swap of the input mint for the output mint at a fixed rate.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{
    constants::{POOL_SEED, RATE},
    errors::DexError,
    transfer::transfer,
};

/// Accounts of the `swap` instruction.
#[derive(Accounts)]
pub struct Swap<'info> {
    /// Authority of the user token accounts.
    pub user: Signer<'info>,
    /// CHECK: PDA that owns the pool token accounts, verified by its seeds. Holds no data.
    #[account(seeds = [POOL_SEED], bump)]
    pub pool: UncheckedAccount<'info>,
    /// Mint the user pays in.
    pub mint_in: InterfaceAccount<'info, Mint>,
    /// Mint the user is paid in.
    pub mint_out: InterfaceAccount<'info, Mint>,
    /// Token account of the user the input is taken from.
    #[account(
        mut,
        token::mint = mint_in,
        token::authority = user,
        token::token_program = token_program
    )]
    pub user_in: InterfaceAccount<'info, TokenAccount>,
    /// Token account the output is paid to.
    #[account(mut, token::mint = mint_out, token::token_program = token_program)]
    pub user_out: InterfaceAccount<'info, TokenAccount>,
    /// Pool token account that receives the input.
    #[account(
        mut,
        token::mint = mint_in,
        token::authority = pool,
        token::token_program = token_program
    )]
    pub pool_in: InterfaceAccount<'info, TokenAccount>,
    /// Pool token account the output is paid from.
    #[account(
        mut,
        token::mint = mint_out,
        token::authority = pool,
        token::token_program = token_program
    )]
    pub pool_out: InterfaceAccount<'info, TokenAccount>,
    /// Token program of both mints.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Takes `amount_in` of the input mint from the user and pays
/// `amount_in * RATE` of the output mint, failing below `min_out`.
pub fn handle_swap(ctx: Context<Swap>, amount_in: u64, min_out: u64) -> Result<()> {
    let amount_out = amount_in.checked_mul(RATE).ok_or(DexError::Overflow)?;
    require!(amount_out >= min_out, DexError::SlippageExceeded);

    let accounts = &ctx.accounts;
    transfer(
        &accounts.token_program,
        &accounts.mint_in,
        &accounts.user_in,
        &accounts.pool_in,
        &accounts.user,
        &[],
        amount_in,
    )?;

    let signer: &[&[&[u8]]] = &[&[POOL_SEED, &[ctx.bumps.pool]]];
    transfer(
        &accounts.token_program,
        &accounts.mint_out,
        &accounts.pool_out,
        &accounts.user_out,
        &accounts.pool,
        signer,
        amount_out,
    )
}
