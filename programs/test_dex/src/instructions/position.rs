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

//! Honest deposits into and withdrawals from a position held by the pool.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{
    constants::{POOL_SEED, POSITION_SEED},
    errors::DexError,
    state::Position,
    transfer::transfer,
};

/// Accounts of the `deposit` instruction.
#[derive(Accounts)]
pub struct Deposit<'info> {
    /// Owner of the position and authority of the source token account.
    pub owner: Signer<'info>,
    /// Pays the rent of the position when it is created.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: PDA that owns the pool token accounts, verified by its seeds. Holds no data.
    #[account(seeds = [POOL_SEED], bump)]
    pub pool: UncheckedAccount<'info>,
    /// Position of the owner for the mint, created if missing.
    #[account(
        init_if_needed,
        payer = payer,
        space = 8 + Position::INIT_SPACE,
        seeds = [POSITION_SEED, owner.key().as_ref(), mint.key().as_ref()],
        bump
    )]
    pub position: Account<'info, Position>,
    /// Mint of the deposited tokens.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Token account of the owner the tokens are taken from.
    #[account(
        mut,
        token::mint = mint,
        token::authority = owner,
        token::token_program = token_program
    )]
    pub source: InterfaceAccount<'info, TokenAccount>,
    /// Pool token account that receives the tokens.
    #[account(
        mut,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_program
    )]
    pub pool_token: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the mint.
    pub token_program: Interface<'info, TokenInterface>,
    /// System program, used to create the position.
    pub system_program: Program<'info, System>,
}

/// Takes `amount` tokens from the owner into the pool and adds them to the
/// owner's position.
pub fn handle_deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
    let accounts = ctx.accounts;
    transfer(
        &accounts.token_program,
        &accounts.mint,
        &accounts.source,
        &accounts.pool_token,
        &accounts.owner,
        &[],
        amount,
    )?;

    let position = &mut accounts.position;
    position.amount = position
        .amount
        .checked_add(amount)
        .ok_or(DexError::Overflow)?;
    position.bump = ctx.bumps.position;
    Ok(())
}

/// Accounts of the `withdraw` instruction.
#[derive(Accounts)]
pub struct Withdraw<'info> {
    /// Owner of the position.
    pub owner: Signer<'info>,
    /// CHECK: PDA that owns the pool token accounts, verified by its seeds. Holds no data.
    #[account(seeds = [POOL_SEED], bump)]
    pub pool: UncheckedAccount<'info>,
    /// Position of the owner for the mint.
    #[account(
        mut,
        seeds = [POSITION_SEED, owner.key().as_ref(), mint.key().as_ref()],
        bump = position.bump
    )]
    pub position: Account<'info, Position>,
    /// Mint of the withdrawn tokens.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Pool token account the tokens are paid from.
    #[account(
        mut,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_program
    )]
    pub pool_token: InterfaceAccount<'info, TokenAccount>,
    /// Any token account of the mint, chosen by the owner.
    #[account(mut, token::mint = mint, token::token_program = token_program)]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the mint.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Takes `amount` off the owner's position and pays it from the pool to
/// the destination.
pub fn handle_withdraw(ctx: Context<Withdraw>, amount: u64) -> Result<()> {
    let position = &mut ctx.accounts.position;
    position.amount = position
        .amount
        .checked_sub(amount)
        .ok_or(DexError::PositionTooSmall)?;

    let accounts = &ctx.accounts;
    let signer: &[&[&[u8]]] = &[&[POOL_SEED, &[ctx.bumps.pool]]];
    transfer(
        &accounts.token_program,
        &accounts.mint,
        &accounts.pool_token,
        &accounts.destination,
        &accounts.pool,
        signer,
        amount,
    )
}
