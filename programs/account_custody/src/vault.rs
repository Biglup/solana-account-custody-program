//! Transfers out of an account vault, signed with the vault seeds.

use anchor_lang::{prelude::*, system_program};
use anchor_spl::token::{self, Mint, Token, TokenAccount};

use crate::{constants::VAULT_SEED, state::CustodyAccount};

/// Transfers `amount` lamports from the vault of `account` to `destination`.
pub fn transfer_sol_from_vault<'info>(
    account: &Account<'info, CustodyAccount>,
    vault: &SystemAccount<'info>,
    destination: &impl ToAccountInfo<'info>,
    amount: u64,
) -> Result<()> {
    let account_key = account.key();
    let signer: &[&[&[u8]]] = &[&[VAULT_SEED, account_key.as_ref(), &[account.vault_bump]]];
    let accounts = system_program::Transfer {
        from: vault.to_account_info(),
        to: destination.to_account_info(),
    };
    let cpi = CpiContext::new_with_signer(System::id(), accounts, signer);
    system_program::transfer(cpi, amount)
}

/// Transfers `amount` tokens from `source`, a vault token account, to `destination`.
pub fn transfer_tokens_from_vault<'info>(
    account: &Account<'info, CustodyAccount>,
    vault: &SystemAccount<'info>,
    mint: &Account<'info, Mint>,
    source: &Account<'info, TokenAccount>,
    destination: &Account<'info, TokenAccount>,
    amount: u64,
) -> Result<()> {
    let account_key = account.key();
    let signer: &[&[&[u8]]] = &[&[VAULT_SEED, account_key.as_ref(), &[account.vault_bump]]];
    let accounts = token::TransferChecked {
        from: source.to_account_info(),
        mint: mint.to_account_info(),
        to: destination.to_account_info(),
        authority: vault.to_account_info(),
    };
    let cpi = CpiContext::new_with_signer(Token::id(), accounts, signer);
    token::transfer_checked(cpi, amount, mint.decimals)
}
