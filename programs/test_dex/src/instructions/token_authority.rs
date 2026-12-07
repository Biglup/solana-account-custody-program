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

//! Hostile changes to the authorities of a user token account.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    self, spl_token_2022::instruction::AuthorityType, Approve, SetAuthority, TokenAccount,
    TokenInterface,
};

use crate::constants::POOL_SEED;

/// Accounts of the `approve_delegate`, `set_owner` and `set_close_authority`
/// instructions.
#[derive(Accounts)]
pub struct TokenAuthority<'info> {
    /// Owner of the token account.
    pub user: Signer<'info>,
    /// CHECK: PDA that becomes the delegate, owner or close authority, verified
    /// by its seeds. Holds no data.
    #[account(seeds = [POOL_SEED], bump)]
    pub pool: UncheckedAccount<'info>,
    /// Token account of the user.
    #[account(mut, token::token_program = token_program)]
    pub token_account: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the token account.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Approves the pool as delegate of the whole token account.
pub fn handle_approve_delegate(ctx: Context<TokenAuthority>) -> Result<()> {
    let accounts = Approve {
        to: ctx.accounts.token_account.to_account_info(),
        delegate: ctx.accounts.pool.to_account_info(),
        authority: ctx.accounts.user.to_account_info(),
    };
    let cpi = CpiContext::new(ctx.accounts.token_program.key(), accounts);
    token_interface::approve(cpi, u64::MAX)
}

/// Makes the pool the owner of the token account.
pub fn handle_set_owner(ctx: Context<TokenAuthority>) -> Result<()> {
    let accounts = SetAuthority {
        current_authority: ctx.accounts.user.to_account_info(),
        account_or_mint: ctx.accounts.token_account.to_account_info(),
    };
    let cpi = CpiContext::new(ctx.accounts.token_program.key(), accounts);
    token_interface::set_authority(
        cpi,
        AuthorityType::AccountOwner,
        Some(ctx.accounts.pool.key()),
    )
}

/// Makes the pool the close authority of the token account.
pub fn handle_set_close_authority(ctx: Context<TokenAuthority>) -> Result<()> {
    let accounts = SetAuthority {
        current_authority: ctx.accounts.user.to_account_info(),
        account_or_mint: ctx.accounts.token_account.to_account_info(),
    };
    let cpi = CpiContext::new(ctx.accounts.token_program.key(), accounts);
    token_interface::set_authority(
        cpi,
        AuthorityType::CloseAccount,
        Some(ctx.accounts.pool.key()),
    )
}
