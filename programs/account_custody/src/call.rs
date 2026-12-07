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

//! Calls signed by a grant vault, and the bounds checked around a grantee's call.
//!
//! Before a grantee's call the grant vault lamports and every grant vault
//! token account among the forwarded accounts are recorded. After the call
//! they are compared, and the only change allowed is a net outflow of the
//! grant's mint.

use anchor_lang::{
    prelude::*,
    solana_program::{
        instruction::{AccountMeta, Instruction},
        program::invoke_signed,
        program_option::COption,
    },
    system_program,
};
use anchor_spl::{token, token_2022, token_interface::TokenAccount};

use crate::errors::CustodyError;

/// State of a grant vault token account.
pub struct TokenSnapshot {
    /// Address of the token account.
    pub key: Pubkey,
    /// Token program that owns the account.
    pub program: Pubkey,
    /// Mint of the held tokens.
    pub mint: Pubkey,
    /// Amount of tokens held.
    pub amount: u64,
    /// Lamports held, less the token amount for a native SOL account.
    pub lamports: u64,
    /// Key allowed to move tokens on behalf of the grant vault, if any.
    pub delegate: COption<Pubkey>,
    /// Amount the delegate may still move.
    pub delegated_amount: u64,
    /// Key allowed to close the account, if any.
    pub close_authority: COption<Pubkey>,
}

/// State of a grant vault and of its token accounts among the forwarded accounts.
pub struct Snapshot {
    /// Lamports held by the grant vault.
    pub lamports: u64,
    /// Grant vault token accounts, each listed once.
    pub tokens: Vec<TokenSnapshot>,
}

/// Calls `program` with `data` and `accounts`, in order and with their
/// signer and writable flags, with `signer` also marked as a signer and
/// signed for with `seeds`.
pub fn invoke_as(
    program: Pubkey,
    accounts: &[AccountInfo],
    data: Vec<u8>,
    signer: Pubkey,
    seeds: &[&[u8]],
) -> Result<()> {
    let metas = accounts
        .iter()
        .map(|info| AccountMeta {
            pubkey: info.key(),
            is_signer: info.is_signer || info.key() == signer,
            is_writable: info.is_writable,
        })
        .collect();
    let ix = Instruction {
        program_id: program,
        accounts: metas,
        data,
    };
    invoke_signed(&ix, accounts, &[seeds]).map_err(Into::into)
}

/// Records the lamports of `grant_vault` and the state of every distinct
/// account in `accounts` that is a token account of `grant_vault`.
pub fn snapshot(grant_vault: &AccountInfo, accounts: &[AccountInfo]) -> Snapshot {
    let mut snapshot = Snapshot {
        lamports: grant_vault.lamports(),
        tokens: Vec::new(),
    };
    for info in accounts {
        if snapshot.tokens.iter().any(|token| token.key == info.key()) {
            continue;
        }
        if let Some(token) = read_token(info, &grant_vault.key()) {
            snapshot.tokens.push(token);
        }
    }
    snapshot
}

/// Checks `grant_vault` and its token accounts against `before` and returns
/// the net outflow of `mint`.
///
/// The grant vault must still be a system account with no data and no fewer
/// lamports. Each recorded token account must still be a token account of
/// the grant vault under the same token program, with the same mint,
/// delegate and close authority, no larger delegated amount and no fewer
/// lamports, and must hold no fewer tokens unless its mint is `mint`. The
/// net outflow is the recorded total of `mint` minus the total after, or
/// zero when the total did not fall.
pub fn verify(
    grant_vault: &AccountInfo,
    accounts: &[AccountInfo],
    before: &Snapshot,
    mint: &Pubkey,
) -> Result<u64> {
    require!(
        grant_vault.owner == &system_program::ID && grant_vault.data_is_empty(),
        CustodyError::VaultChanged
    );
    require!(
        grant_vault.lamports() >= before.lamports,
        CustodyError::UnexpectedOutflow
    );

    let mut total_before: u64 = 0;
    let mut total_after: u64 = 0;
    for token in &before.tokens {
        let after = accounts
            .iter()
            .find(|info| info.key() == token.key)
            .and_then(|info| read_token(info, &grant_vault.key()))
            .ok_or(CustodyError::VaultChanged)?;
        require!(
            after.program == token.program
                && after.mint == token.mint
                && after.delegate == token.delegate
                && after.delegated_amount <= token.delegated_amount
                && after.close_authority == token.close_authority,
            CustodyError::VaultChanged
        );
        require!(
            after.lamports >= token.lamports,
            CustodyError::UnexpectedOutflow
        );
        if token.mint == *mint {
            total_before = total_before
                .checked_add(token.amount)
                .ok_or(CustodyError::Overflow)?;
            total_after = total_after
                .checked_add(after.amount)
                .ok_or(CustodyError::Overflow)?;
        } else {
            require!(
                after.amount >= token.amount,
                CustodyError::UnexpectedOutflow
            );
        }
    }

    Ok(total_before.saturating_sub(total_after))
}

/// Reads `info` as a token account of `grant_vault` under SPL Token or
/// Token-2022. Returns `None` for any other account.
fn read_token(info: &AccountInfo, grant_vault: &Pubkey) -> Option<TokenSnapshot> {
    let program = *info.owner;
    if program != token::ID && program != token_2022::ID {
        return None;
    }
    let data = info.try_borrow_data().ok()?;
    let account = TokenAccount::try_deserialize(&mut &data[..]).ok()?;
    if account.owner != *grant_vault {
        return None;
    }
    let lamports = if account.is_native.is_some() {
        info.lamports().saturating_sub(account.amount)
    } else {
        info.lamports()
    };
    Some(TokenSnapshot {
        key: info.key(),
        program,
        mint: account.mint,
        amount: account.amount,
        lamports,
        delegate: account.delegate,
        delegated_amount: account.delegated_amount,
        close_authority: account.close_authority,
    })
}
