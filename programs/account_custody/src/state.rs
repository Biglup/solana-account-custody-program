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

impl Grant {
    /// Returns whether the grant can be spent at unix timestamp `now`.
    ///
    /// A grant is live while it was issued under the account's current
    /// generation and `now` is not past its expiry.
    pub fn is_live(&self, account: &CustodyAccount, now: i64) -> bool {
        self.generation == account.generation && now <= self.expires_at
    }

    /// Lowers the remaining cap by `amount` sent to `recipient` at unix
    /// timestamp `now`.
    ///
    /// The grant must be live, `amount` must be greater than zero and within
    /// both caps, and `recipient` must be listed when the list is not empty.
    pub fn spend(
        &mut self,
        account: &CustodyAccount,
        now: i64,
        amount: u64,
        recipient: &Pubkey,
    ) -> Result<()> {
        require!(
            self.generation == account.generation,
            CustodyError::GrantDead
        );
        require!(now <= self.expires_at, CustodyError::GrantExpired);
        require!(amount > 0, CustodyError::ZeroAmount);
        require!(
            amount <= self.per_call_cap,
            CustodyError::PerCallCapExceeded
        );
        require!(
            self.recipients.is_empty() || self.recipients.contains(recipient),
            CustodyError::RecipientNotAllowed
        );

        self.remaining = self
            .remaining
            .checked_sub(amount)
            .ok_or(CustodyError::CapExceeded)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expiry of every test grant.
    const EXPIRES_AT: i64 = 1_000;

    /// Returns an account at `generation`.
    fn account(generation: u64) -> CustodyAccount {
        CustodyAccount {
            owner: Pubkey::new_unique(),
            devices: vec![],
            generation,
            next_grant_id: 0,
            bump: 0,
            vault_bump: 0,
        }
    }

    /// Returns a grant issued under `generation` that expires at [`EXPIRES_AT`].
    fn grant(generation: u64) -> Grant {
        Grant {
            account: Pubkey::new_unique(),
            id: 0,
            grantee: Pubkey::new_unique(),
            generation,
            mint: None,
            per_call_cap: 1,
            remaining: 1,
            expires_at: EXPIRES_AT,
            recipients: vec![],
            bump: 0,
        }
    }

    #[test]
    fn live_before_expiry() {
        assert!(grant(2).is_live(&account(2), EXPIRES_AT - 1));
    }

    #[test]
    fn live_at_expiry() {
        assert!(grant(2).is_live(&account(2), EXPIRES_AT));
    }

    #[test]
    fn dead_after_expiry() {
        assert!(!grant(2).is_live(&account(2), EXPIRES_AT + 1));
    }

    #[test]
    fn dead_on_generation_mismatch() {
        assert!(!grant(2).is_live(&account(3), EXPIRES_AT - 1));
    }

    #[test]
    fn spend_lowers_remaining() {
        let mut grant = grant(0);
        grant.remaining = 5;
        grant.per_call_cap = 3;

        grant
            .spend(&account(0), EXPIRES_AT, 3, &Pubkey::new_unique())
            .expect("spend failed");

        assert_eq!(grant.remaining, 2);
    }

    #[test]
    fn spend_refuses_more_than_remaining() {
        let mut grant = grant(0);
        grant.remaining = 2;
        grant.per_call_cap = 3;

        let result = grant.spend(&account(0), EXPIRES_AT, 3, &Pubkey::new_unique());

        assert_eq!(result, Err(CustodyError::CapExceeded.into()));
        assert_eq!(grant.remaining, 2);
    }

    #[test]
    fn spend_refuses_dead_grant_before_expiry_check() {
        let mut grant = grant(0);

        let result = grant.spend(&account(1), EXPIRES_AT + 1, 1, &Pubkey::new_unique());

        assert_eq!(result, Err(CustodyError::GrantDead.into()));
    }
}
