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

//! Device approvals of the instructions that act on an account.

use anchor_lang::prelude::*;

use crate::{
    constants::MAX_PASSKEYS,
    errors::CustodyError,
    passkey::{verify_all, PasskeyApproval},
    state::{CustodyAccount, Device},
};

/// Number of approvals an instruction needs.
#[derive(Clone, Copy)]
pub enum Quorum {
    /// The account's threshold of distinct devices.
    Threshold,
    /// Any one device, whatever the threshold.
    One,
}

/// Checks that `signers` and `passkeys` approve the current instruction on
/// `account` with `quorum`.
///
/// Approvals are the distinct Ed25519 devices among `signers`, counted by
/// [`CustodyAccount::approvals`], and the distinct Secp256r1 devices of
/// `passkeys`. `passkeys` holds at most [`MAX_PASSKEYS`] approvals
/// (`TooManyPasskeys`), each of which must pass the checks of
/// [`crate::passkey`] at the account's nonce and name a device of the
/// account (`NotDevice`). When `passkeys` is not empty the nonce then rises
/// by one, so the approvals cannot be replayed. No approval at all fails
/// with `NotDevice`, and fewer than `quorum` with `NotEnoughApprovals`.
pub fn approve<'info>(
    account: &mut Account<'info, CustodyAccount>,
    signers: &[&Option<Signer<'info>>],
    instructions_sysvar: &AccountInfo<'info>,
    passkeys: &[PasskeyApproval],
    quorum: Quorum,
) -> Result<()> {
    require!(
        passkeys.len() <= MAX_PASSKEYS,
        CustodyError::TooManyPasskeys
    );
    let signers: Vec<Pubkey> = signers
        .iter()
        .filter_map(|signer| signer.as_ref().map(Key::key))
        .collect();
    let keys = if passkeys.is_empty() {
        Vec::new()
    } else {
        let keys = verify_all(instructions_sysvar, &account.key(), account.nonce, passkeys)?;
        require!(
            keys.iter()
                .all(|key| account.devices.contains(&Device::Secp256r1(*key))),
            CustodyError::NotDevice
        );
        account.nonce = account.nonce.checked_add(1).ok_or(CustodyError::Overflow)?;
        keys
    };

    let approvals = account.approvals(&signers, &keys);
    let required = match quorum {
        Quorum::Threshold => usize::from(account.threshold),
        Quorum::One => 1,
    };
    require!(approvals > 0, CustodyError::NotDevice);
    require!(approvals >= required, CustodyError::NotEnoughApprovals);
    Ok(())
}
