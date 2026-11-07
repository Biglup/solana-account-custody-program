//! Device signers of the instructions that need the account's threshold.

use anchor_lang::prelude::*;

/// Returns the keys of `device` and of `second_device` and `third_device`
/// when present, for [`CustodyAccount::is_approved`](crate::state::CustodyAccount::is_approved).
pub fn approvers<'info>(
    device: &Signer<'info>,
    second_device: &Option<Signer<'info>>,
    third_device: &Option<Signer<'info>>,
) -> Vec<Pubkey> {
    [Some(device), second_device.as_ref(), third_device.as_ref()]
        .into_iter()
        .flatten()
        .map(Key::key)
        .collect()
}
