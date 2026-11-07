//! Hostile moves of the lamports held by a user token account.

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    self, SyncNative, TokenAccount, TokenInterface, WithdrawExcessLamports,
};

/// Accounts of the `withdraw_excess_lamports` instruction.
#[derive(Accounts)]
pub struct WithdrawExcess<'info> {
    /// Owner of the token account.
    pub user: Signer<'info>,
    /// Token account of the user holding lamports above its rent.
    #[account(mut, token::token_program = token_program)]
    pub token_account: InterfaceAccount<'info, TokenAccount>,
    /// Account that receives the lamports.
    #[account(mut)]
    pub destination: SystemAccount<'info>,
    /// Token program of the token account.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Moves the lamports of the token account above its rent to the destination.
pub fn handle_withdraw_excess_lamports(ctx: Context<WithdrawExcess>) -> Result<()> {
    let accounts = WithdrawExcessLamports {
        source: ctx.accounts.token_account.to_account_info(),
        destination: ctx.accounts.destination.to_account_info(),
        authority: ctx.accounts.user.to_account_info(),
    };
    let cpi = CpiContext::new(ctx.accounts.token_program.key(), accounts);
    token_interface::withdraw_excess_lamports(cpi)
}

/// Accounts of the `sync_native` instruction.
#[derive(Accounts)]
pub struct SyncUserNative<'info> {
    /// Native SOL token account of the user.
    #[account(mut, token::token_program = token_program)]
    pub token_account: InterfaceAccount<'info, TokenAccount>,
    /// Token program of the token account.
    pub token_program: Interface<'info, TokenInterface>,
}

/// Raises the token amount of the native token account to its lamports above rent.
pub fn handle_sync_native(ctx: Context<SyncUserNative>) -> Result<()> {
    let accounts = SyncNative {
        account: ctx.accounts.token_account.to_account_info(),
    };
    let cpi = CpiContext::new(ctx.accounts.token_program.key(), accounts);
    token_interface::sync_native(cpi)
}
