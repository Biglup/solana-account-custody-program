//! Signer seeds of vaults and grant vaults, and the transfers they sign.

use std::slice;

use anchor_lang::{prelude::*, system_program};
use anchor_spl::token::{self, CloseAccount, Mint, Token, TokenAccount};

use crate::constants::{GRANT_VAULT_SEED, VAULT_SEED};

/// Returns the signer seeds of the vault of the account at `account`.
pub fn vault_seeds<'a>(account: &'a Pubkey, bump: &'a u8) -> [&'a [u8]; 3] {
    [VAULT_SEED, account.as_ref(), slice::from_ref(bump)]
}

/// Returns the signer seeds of the grant vault of grant `id`, as little
/// endian bytes, of the account at `account`.
pub fn grant_vault_seeds<'a>(account: &'a Pubkey, id: &'a [u8; 8], bump: &'a u8) -> [&'a [u8]; 4] {
    [
        GRANT_VAULT_SEED,
        account.as_ref(),
        id,
        slice::from_ref(bump),
    ]
}

/// Transfers `amount` lamports from `from`, a vault or grant vault signed
/// for with `seeds`, to `to`.
pub fn transfer_sol<'info>(
    from: &SystemAccount<'info>,
    to: &impl ToAccountInfo<'info>,
    seeds: &[&[u8]],
    amount: u64,
) -> Result<()> {
    let accounts = system_program::Transfer {
        from: from.to_account_info(),
        to: to.to_account_info(),
    };
    let signer = [seeds];
    let cpi = CpiContext::new_with_signer(System::id(), accounts, &signer);
    system_program::transfer(cpi, amount)
}

/// Transfers `amount` tokens from `source` to `destination`, authorized by
/// `authority`, a vault or grant vault signed for with `seeds`.
pub fn transfer_tokens<'info>(
    mint: &Account<'info, Mint>,
    source: &Account<'info, TokenAccount>,
    destination: &Account<'info, TokenAccount>,
    authority: &SystemAccount<'info>,
    seeds: &[&[u8]],
    amount: u64,
) -> Result<()> {
    let accounts = token::TransferChecked {
        from: source.to_account_info(),
        mint: mint.to_account_info(),
        to: destination.to_account_info(),
        authority: authority.to_account_info(),
    };
    let signer = [seeds];
    let cpi = CpiContext::new_with_signer(Token::id(), accounts, &signer);
    token::transfer_checked(cpi, amount, mint.decimals)
}

/// Closes the empty token account `account`, owned by `authority`, a vault
/// or grant vault signed for with `seeds`, and moves its rent to `destination`.
pub fn close_token_account<'info>(
    account: &Account<'info, TokenAccount>,
    destination: &SystemAccount<'info>,
    authority: &SystemAccount<'info>,
    seeds: &[&[u8]],
) -> Result<()> {
    let accounts = CloseAccount {
        account: account.to_account_info(),
        destination: destination.to_account_info(),
        authority: authority.to_account_info(),
    };
    let signer = [seeds];
    let cpi = CpiContext::new_with_signer(Token::id(), accounts, &signer);
    token::close_account(cpi)
}
