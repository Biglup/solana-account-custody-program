//! Replaces the device keys of an account.

use anchor_lang::prelude::*;

use crate::{constants::ACCOUNT_SEED, errors::CustodyError, state::CustodyAccount};

/// Accounts of the `set_devices` instruction.
#[derive(Accounts)]
pub struct SetDevices<'info> {
    /// A current device of the account.
    pub device: Signer<'info>,
    /// The account whose devices are replaced.
    #[account(
        mut,
        seeds = [ACCOUNT_SEED, account.owner.as_ref()],
        bump = account.bump,
        constraint = account.is_device(&device.key()) @ CustodyError::NotDevice
    )]
    pub account: Account<'info, CustodyAccount>,
}

/// Replaces the device list with `devices`.
///
/// The new list must hold 1 to [`MAX_DEVICES`](crate::constants::MAX_DEVICES)
/// distinct keys. Removed devices lose their authority at once.
pub fn handle_set_devices(ctx: Context<SetDevices>, devices: Vec<Pubkey>) -> Result<()> {
    CustodyAccount::validate_devices(&devices)?;
    ctx.accounts.account.devices = devices;
    Ok(())
}
