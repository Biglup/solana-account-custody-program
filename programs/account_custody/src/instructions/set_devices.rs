//! Replaces the device keys of an account.

use anchor_lang::prelude::*;

use crate::{
    approval::approvers, constants::ACCOUNT_SEED, errors::CustodyError, state::CustodyAccount,
};

/// Accounts of the `set_devices` instruction.
///
/// The device, the second device and the third device must include the
/// account's threshold of distinct devices.
#[derive(Accounts)]
pub struct SetDevices<'info> {
    /// A current device of the account.
    pub device: Signer<'info>,
    /// Another device approving the instruction, or none.
    pub second_device: Option<Signer<'info>>,
    /// A third device approving the instruction, or none.
    pub third_device: Option<Signer<'info>>,
    /// The account whose devices are replaced.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice,
        constraint = account.is_approved(&approvers(&device, &second_device, &third_device)) @ CustodyError::NotEnoughApprovals
    )]
    pub account: Account<'info, CustodyAccount>,
}

/// Replaces the device list with `devices` and the threshold with
/// `threshold`.
///
/// The new list must hold 1 to [`MAX_DEVICES`](crate::constants::MAX_DEVICES)
/// distinct keys, and the threshold must be 1 to the number of devices, at
/// most [`MAX_THRESHOLD`](crate::constants::MAX_THRESHOLD). Removed devices
/// lose their authority at once.
pub fn handle_set_devices(
    ctx: Context<SetDevices>,
    devices: Vec<Pubkey>,
    threshold: u8,
) -> Result<()> {
    CustodyAccount::validate_devices(&devices, threshold)?;
    let account = &mut ctx.accounts.account;
    account.devices = devices;
    account.threshold = threshold;
    Ok(())
}
