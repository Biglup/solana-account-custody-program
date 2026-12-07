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

//! Signer seeds of vaults, grant vaults and stake accounts, and the
//! transfers they sign.

use std::slice;

use anchor_lang::{prelude::*, solana_program::program::invoke_signed, system_program};
use anchor_spl::{
    token_2022::spl_token_2022::{
        extension::{transfer_hook, StateWithExtensions},
        instruction::transfer_checked,
        state::Mint as MintState,
    },
    token_interface::{self, CloseAccount, Mint, TokenAccount, TokenInterface},
};
use spl_transfer_hook_interface::onchain::add_extra_accounts_for_execute_cpi;

use crate::constants::{GRANT_VAULT_SEED, STAKE_SEED, VAULT_SEED};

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

/// Returns the signer seeds of stake account `index`, as little endian
/// bytes, of the account at `account`.
pub fn stake_seeds<'a>(account: &'a Pubkey, index: &'a [u8; 4], bump: &'a u8) -> [&'a [u8]; 4] {
    [STAKE_SEED, account.as_ref(), index, slice::from_ref(bump)]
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

/// Transfers `amount` tokens from `source` to `destination` with
/// `transfer_checked` of `token_program`, authorized by `authority`, a vault
/// or grant vault signed for with `seeds`.
///
/// When the mint has a transfer hook, the hook program, its validation
/// account and the extra accounts it lists are taken from `extra_accounts`
/// and passed on, so the token program can invoke the hook. A mint with a
/// transfer fee withholds the fee from what `destination` receives.
#[allow(clippy::too_many_arguments)]
pub fn transfer_tokens<'info>(
    token_program: &Interface<'info, TokenInterface>,
    mint: &InterfaceAccount<'info, Mint>,
    source: &InterfaceAccount<'info, TokenAccount>,
    destination: &InterfaceAccount<'info, TokenAccount>,
    authority: &SystemAccount<'info>,
    seeds: &[&[u8]],
    extra_accounts: &[AccountInfo<'info>],
    amount: u64,
) -> Result<()> {
    let source = source.to_account_info();
    let mint_info = mint.to_account_info();
    let destination = destination.to_account_info();
    let authority = authority.to_account_info();
    let mut ix = transfer_checked(
        &token_program.key(),
        source.key,
        mint_info.key,
        destination.key,
        authority.key,
        &[],
        amount,
        mint.decimals,
    )?;
    let mut infos = vec![
        source.clone(),
        mint_info.clone(),
        destination.clone(),
        authority.clone(),
    ];
    if let Some(hook) = transfer_hook_program(&mint_info)? {
        add_extra_accounts_for_execute_cpi(
            &mut ix,
            &mut infos,
            &hook,
            source,
            mint_info,
            destination,
            authority,
            amount,
            extra_accounts,
        )?;
    }
    invoke_signed(&ix, &infos, &[seeds]).map_err(Into::into)
}

/// Closes the empty token account `account` of `token_program`, owned by
/// `authority`, a vault or grant vault signed for with `seeds`, and moves
/// its rent to `destination`.
pub fn close_token_account<'info>(
    token_program: &Interface<'info, TokenInterface>,
    account: &InterfaceAccount<'info, TokenAccount>,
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
    let cpi = CpiContext::new_with_signer(token_program.key(), accounts, &signer);
    token_interface::close_account(cpi)
}

/// Returns the transfer hook program of `mint`, or `None` when it has none.
fn transfer_hook_program(mint: &AccountInfo) -> Result<Option<Pubkey>> {
    let data = mint.try_borrow_data()?;
    let state = StateWithExtensions::<MintState>::unpack(&data)?;
    Ok(transfer_hook::get_program_id(&state))
}
