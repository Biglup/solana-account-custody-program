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

//! Creates a user's account and fixes its vault address.

use anchor_lang::prelude::*;

use crate::{
    constants::{ACCOUNT_SEED, VAULT_SEED},
    errors::CustodyError,
    state::{CustodyAccount, Device},
};

/// Accounts of the `create_account` instruction.
#[derive(Accounts)]
pub struct CreateAccount<'info> {
    /// Key the account is derived from. Must be one of the Ed25519 devices.
    pub owner: Signer<'info>,
    /// Pays the rent of the new account. May differ from the owner.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The new account.
    #[account(
        init,
        payer = payer,
        space = 8 + CustodyAccount::INIT_SPACE,
        seeds = [ACCOUNT_SEED, owner.key().as_ref()],
        bump
    )]
    pub account: Account<'info, CustodyAccount>,
    /// System program, used to create the account.
    pub system_program: Program<'info, System>,
}

/// Initializes the account with `devices`, `threshold`, generation 0 and no
/// grants issued.
///
/// The device list and threshold must pass
/// [`CustodyAccount::validate_devices`], and the list must hold the owner
/// as an Ed25519 device.
pub fn handle_create_account(
    ctx: Context<CreateAccount>,
    devices: Vec<Device>,
    threshold: u8,
) -> Result<()> {
    CustodyAccount::validate_devices(&devices, threshold)?;
    require!(
        devices.contains(&Device::Ed25519(ctx.accounts.owner.key())),
        CustodyError::OwnerNotDevice
    );

    let account_key = ctx.accounts.account.key();
    let (_, vault_bump) =
        Pubkey::find_program_address(&[VAULT_SEED, account_key.as_ref()], ctx.program_id);

    ctx.accounts.account.set_inner(CustodyAccount {
        owner: ctx.accounts.owner.key(),
        devices,
        threshold,
        generation: 0,
        next_grant_id: 0,
        nonce: 0,
        bump: ctx.bumps.account,
        vault_bump,
    });

    Ok(())
}
