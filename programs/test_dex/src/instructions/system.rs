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

//! Hostile system program calls on the user account.

use anchor_lang::{prelude::*, system_program};

/// Accounts of the `assign_user` and `allocate_user` instructions.
#[derive(Accounts)]
pub struct AssignUser<'info> {
    /// System account handed to the test exchange.
    #[account(mut)]
    pub user: Signer<'info>,
    /// System program, used for the assignment.
    pub system_program: Program<'info, System>,
}

/// Makes the test exchange the owner of the user account.
pub fn handle_assign_user(ctx: Context<AssignUser>) -> Result<()> {
    let accounts = system_program::Assign {
        account_to_assign: ctx.accounts.user.to_account_info(),
    };
    let cpi = CpiContext::new(System::id(), accounts);
    system_program::assign(cpi, &crate::ID)
}

/// Gives the user account `space` bytes of data.
pub fn handle_allocate_user(ctx: Context<AssignUser>, space: u64) -> Result<()> {
    let accounts = system_program::Allocate {
        account_to_allocate: ctx.accounts.user.to_account_info(),
    };
    let cpi = CpiContext::new(System::id(), accounts);
    system_program::allocate(cpi, space)
}

/// Accounts of the `drain_sol` instruction.
#[derive(Accounts)]
pub struct DrainSol<'info> {
    /// System account the lamports are taken from.
    #[account(mut)]
    pub user: Signer<'info>,
    /// Account that receives the lamports.
    #[account(mut)]
    pub destination: SystemAccount<'info>,
    /// System program, used for the transfer.
    pub system_program: Program<'info, System>,
}

/// Transfers `amount` lamports from the user to the destination.
pub fn handle_drain_sol(ctx: Context<DrainSol>, amount: u64) -> Result<()> {
    let accounts = system_program::Transfer {
        from: ctx.accounts.user.to_account_info(),
        to: ctx.accounts.destination.to_account_info(),
    };
    let cpi = CpiContext::new(System::id(), accounts);
    system_program::transfer(cpi, amount)
}
