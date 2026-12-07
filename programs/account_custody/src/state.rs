//! Accounts stored by the program.

use anchor_lang::prelude::*;

use crate::{
    constants::{FORBIDDEN_PROGRAMS, MAX_DEVICES, MAX_PROGRAMS, MAX_RECIPIENTS},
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
        require!(is_distinct(devices), CustodyError::DuplicateDevice);
        Ok(())
    }
}

/// Returns whether no key appears twice in `keys`.
pub fn is_distinct(keys: &[Pubkey]) -> bool {
    (1..keys.len()).all(|index| !keys[index..].contains(&keys[index - 1]))
}

/// Permission for one grantee key to move one asset out of an account vault,
/// or, for a call grant, out of the grant's own grant vault through calls.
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
    /// Programs the grantee may call with the grant vault as signer. A non
    /// empty list makes a call grant, which cannot transfer. Empty makes a
    /// transfer grant, which cannot call.
    #[max_len(MAX_PROGRAMS)]
    pub programs: Vec<Pubkey>,
    /// Bump of the grant PDA.
    pub bump: u8,
}

impl Grant {
    /// Checks the terms of a grant issued or renewed at unix timestamp
    /// `now`, with its full cap remaining.
    ///
    /// The per call cap must be greater than zero and at most the remaining
    /// cap, the expiry in the future and the recipients at most
    /// [`MAX_RECIPIENTS`] distinct keys. The programs must be at most
    /// [`MAX_PROGRAMS`] distinct keys, none of them in
    /// [`FORBIDDEN_PROGRAMS`], and only a token grant may list any.
    pub fn check_terms(&self, now: i64) -> Result<()> {
        require!(
            self.per_call_cap > 0 && self.per_call_cap <= self.remaining,
            CustodyError::InvalidCap
        );
        require!(self.expires_at > now, CustodyError::InvalidExpiry);
        require!(
            self.recipients.len() <= MAX_RECIPIENTS,
            CustodyError::TooManyRecipients
        );
        require!(
            is_distinct(&self.recipients),
            CustodyError::DuplicateRecipient
        );
        require!(
            self.programs.len() <= MAX_PROGRAMS,
            CustodyError::TooManyPrograms
        );
        require!(is_distinct(&self.programs), CustodyError::DuplicateProgram);
        require!(
            self.programs.is_empty() || self.mint.is_some(),
            CustodyError::CallsNeedTokenGrant
        );
        require!(
            self.programs
                .iter()
                .all(|program| !FORBIDDEN_PROGRAMS.contains(program)),
            CustodyError::ForbiddenProgram
        );
        Ok(())
    }

    /// Checks that the grant is live under `account` and not expired at unix
    /// timestamp `now`.
    pub fn check_live(&self, account: &CustodyAccount, now: i64) -> Result<()> {
        require!(
            self.generation == account.generation,
            CustodyError::GrantDead
        );
        require!(now <= self.expires_at, CustodyError::GrantExpired);
        Ok(())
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
        self.check_live(account, now)?;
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
            programs: vec![],
            bump: 0,
        }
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
