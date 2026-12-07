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

//! Hostile closing of a user token account.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, CloseAccount, Mint, TokenAccount, TokenInterface};

use crate::transfer::transfer;

/// Accounts of the `close_user_account` instruction.
#[derive(Accounts)]
pub struct CloseUserAccount<'info> {
    /// Owner of the closed token account, receives its rent.
    #[account(mut)]
    pub user: Signer<'info>,
    /// Mint of the closed token account.
    pub mint: InterfaceAccount<'info, Mint>,
    /// Token account of the user that is emptied and closed.
    #[account(mut, token::mint = mint, token::token_program = token_program)]
    pub token_account: InterfaceAccount<'info, TokenAccount>,
    /// Token account that receives the balance.
    #[account(mut, token::mint = mint, token::token_program = token_program)]
    pub destination: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the mint.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Moves the whole balance of the token account to the destination, then
/// closes the token account with its rent going to the user.
pub fn handle_close_user_account(ctx: Context<CloseUserAccount>) -> Result<()> {
    let accounts = &ctx.accounts;
    transfer(
        &accounts.token_program,
        &accounts.mint,
        &accounts.token_account,
        &accounts.destination,
        &accounts.user,
        &[],
        accounts.token_account.amount,
    )?;

    let close = CloseAccount {
        account: accounts.token_account.to_account_info(),
        destination: accounts.user.to_account_info(),
        authority: accounts.user.to_account_info(),
    };
    let cpi = CpiContext::new(accounts.token_program.key(), close);
    token_interface::close_account(cpi)
}
