//! Accounts stored by the program.

use anchor_lang::prelude::*;

use crate::{
    constants::{MAX_DEVICES, MAX_RECIPIENTS},
    errors::CustodyError,
};

/// A user's smart account, controlled by its device keys.
///
/// Its vault PDA holds the funds and is the account's permanent address.
#[account]
#[derive(InitSpace)]
pub struct CustodyAccount {
    /// Key that created the account. Part of the seeds, never changes.
    pub owner: Pubkey,
    /// Device keys, any of which has full authority over the account.
    #[max_len(MAX_DEVICES)]
    pub devices: Vec<Pubkey>,
    /// Grants issued under an older generation are dead.
    pub generation: u64,
    /// Id assigned to the next issued grant.
    pub next_grant_id: u64,
    /// Bump of the account PDA.
    pub bump: u8,
    /// Bump of the vault PDA.
    pub vault_bump: u8,
}

impl CustodyAccount {
    /// Returns whether `key` is one of the account's devices.
    pub fn is_device(&self, key: &Pubkey) -> bool {
        self.devices.contains(key)
    }

    /// Checks that `devices` holds 1 to [`MAX_DEVICES`] distinct keys.
    pub fn validate_devices(devices: &[Pubkey]) -> Result<()> {
        require!(!devices.is_empty(), CustodyError::NoDevices);
        require!(devices.len() <= MAX_DEVICES, CustodyError::TooManyDevices);

        for (index, device) in devices.iter().enumerate() {
            require!(
                !devices[index + 1..].contains(device),
                CustodyError::DuplicateDevice
            );
        }

        Ok(())
    }
}

/// Permission for one grantee key to move one asset out of an account vault.
#[account]
#[derive(InitSpace)]
pub struct Grant {
    /// Account the grant belongs to.
    pub account: Pubkey,
    /// Grant id, unique within the account.
    pub id: u64,
    /// Key allowed to spend under this grant.
    pub grantee: Pubkey,
    /// Account generation at issuance.
    pub generation: u64,
    /// Mint of the granted SPL token, or `None` for SOL.
    pub mint: Option<Pubkey>,
    /// Maximum amount a single spend can move.
    pub per_call_cap: u64,
    /// Amount left to spend.
    pub remaining: u64,
    /// Unix timestamp after which the grant can no longer be spent.
    pub expires_at: i64,
    /// Allowed recipients. Empty allows any recipient.
    #[max_len(MAX_RECIPIENTS)]
    pub recipients: Vec<Pubkey>,
    /// Bump of the grant PDA.
    pub bump: u8,
}
