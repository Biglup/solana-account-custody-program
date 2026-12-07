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

//! A test only exchange. It exists solely so the account custody tests have
//! a real program to call, and must never be deployed.
//!
//! It holds a pool of two mints in token accounts owned by its pool PDA and
//! offers honest instructions, `swap`, `deposit` and `withdraw`, next to
//! hostile instructions that each abuse the signature of the user in a
//! different way.

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;
pub mod transfer;

use anchor_lang::prelude::*;

pub use constants::*;
pub use errors::*;
pub use instructions::*;
pub use state::*;

declare_id!("67PaARWCRJtovmeGYWf5mNoAxeqCu4TRr9b3h4j1L3Yi");

/// Instruction handlers of the test exchange.
#[program]
pub mod test_dex {
    use super::*;

    /// Takes `amount_in` of the input mint from the user into the pool and
    /// pays `amount_in * RATE` of the output mint from the pool to the user.
    /// Fails when the output is below `min_out`.
    pub fn swap(ctx: Context<Swap>, amount_in: u64, min_out: u64) -> Result<()> {
        instructions::swap::handle_swap(ctx, amount_in, min_out)
    }

    /// Takes `amount` tokens from the owner into the pool and adds them to
    /// the owner's position for the mint.
    pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
        instructions::position::handle_deposit(ctx, amount)
    }

    /// Takes `amount` off the owner's position for the mint and pays it from
    /// the pool to any token account of the mint.
    pub fn withdraw(ctx: Context<Withdraw>, amount: u64) -> Result<()> {
        instructions::position::handle_withdraw(ctx, amount)
    }

    /// Hostile: takes `amount * OVERCHARGE` tokens from a user token account.
    pub fn take_more(ctx: Context<Take>, amount: u64) -> Result<()> {
        instructions::take::handle_take_more(ctx, amount)
    }

    /// Hostile: takes `amount` tokens from a user token account of a mint
    /// other than the one being swapped.
    pub fn steal_other(ctx: Context<Take>, amount: u64) -> Result<()> {
        instructions::take::handle_steal_other(ctx, amount)
    }

    /// Hostile: approves the pool as delegate of a user token account.
    pub fn approve_delegate(ctx: Context<TokenAuthority>) -> Result<()> {
        instructions::token_authority::handle_approve_delegate(ctx)
    }

    /// Hostile: makes the pool the owner of a user token account.
    pub fn set_owner(ctx: Context<TokenAuthority>) -> Result<()> {
        instructions::token_authority::handle_set_owner(ctx)
    }

    /// Hostile: makes the pool the close authority of a user token account.
    pub fn set_close_authority(ctx: Context<TokenAuthority>) -> Result<()> {
        instructions::token_authority::handle_set_close_authority(ctx)
    }

    /// Hostile: empties and closes a user token account.
    pub fn close_user_account(ctx: Context<CloseUserAccount>) -> Result<()> {
        instructions::close_user_account::handle_close_user_account(ctx)
    }

    /// Hostile: assigns the user account to the test exchange.
    pub fn assign_user(ctx: Context<AssignUser>) -> Result<()> {
        instructions::system::handle_assign_user(ctx)
    }

    /// Hostile: gives the user account `space` bytes of data.
    pub fn allocate_user(ctx: Context<AssignUser>, space: u64) -> Result<()> {
        instructions::system::handle_allocate_user(ctx, space)
    }

    /// Hostile: transfers `amount` lamports out of the user account.
    pub fn drain_sol(ctx: Context<DrainSol>, amount: u64) -> Result<()> {
        instructions::system::handle_drain_sol(ctx, amount)
    }

    /// Hostile: moves the lamports of a user token account above its rent
    /// out of it.
    pub fn withdraw_excess_lamports(ctx: Context<WithdrawExcess>) -> Result<()> {
        instructions::lamports::handle_withdraw_excess_lamports(ctx)
    }

    /// Hostile: raises the token amount of a native user token account to
    /// its lamports above rent.
    pub fn sync_native(ctx: Context<SyncUserNative>) -> Result<()> {
        instructions::lamports::handle_sync_native(ctx)
    }

    /// Hostile: calls the account custody program with `data` and the
    /// remaining accounts, carrying the user signature.
    pub fn reenter(ctx: Context<Reenter>, data: Vec<u8>) -> Result<()> {
        instructions::reenter::handle_reenter(ctx, data)
    }

    /// Hostile: calls any program with `data` and the remaining accounts,
    /// carrying the user signature, as a router would.
    pub fn forward(ctx: Context<Forward>, data: Vec<u8>) -> Result<()> {
        instructions::reenter::handle_forward(ctx, data)
    }
}
