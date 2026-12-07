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

//! Accounts stored by the program.

use anchor_lang::prelude::*;

use crate::{
    constants::{
        FORBIDDEN_PROGRAMS, MAX_DEVICES, MAX_PASSKEYS, MAX_PROGRAMS, MAX_RECIPIENTS, MAX_SIGNERS,
        MAX_THRESHOLD, MIN_PERIOD, PASSKEY_KEY_LEN,
    },
    errors::CustodyError,
};

/// A key that approves an account's instructions.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum Device {
    /// A Solana key that approves by signing the transaction.
    Ed25519(Pubkey),
    /// A WebAuthn passkey, by its compressed P-256 public key, that approves
    /// through a secp256r1 signature verification in the transaction.
    Secp256r1([u8; PASSKEY_KEY_LEN]),
}

/// A user's smart account, controlled by its devices.
///
/// Its vault PDA holds the funds and is the account's permanent address.
/// Sensitive instructions need `threshold` distinct devices to approve. Any
/// one device can still close grants, revoke every grant and sweep a grant
/// vault.
#[account]
#[derive(InitSpace)]
pub struct CustodyAccount {
    /// Key that created the account. Part of the seeds, never changes.
    pub owner: Pubkey,
    /// Devices that approve the account's instructions.
    #[max_len(MAX_DEVICES)]
    pub devices: Vec<Device>,
    /// Number of distinct devices that must approve a sensitive instruction.
    pub threshold: u8,
    /// Grants issued under an older generation are dead.
    pub generation: u64,
    /// Id assigned to the next issued grant.
    pub next_grant_id: u64,
    /// Number of instructions approved by passkeys so far. Part of every
    /// passkey challenge, so an approval cannot be replayed.
    pub nonce: u64,
    /// Bump of the account PDA.
    pub bump: u8,
    /// Bump of the vault PDA.
    pub vault_bump: u8,
}

impl CustodyAccount {
    /// Returns how many distinct devices of the account are among the
    /// Ed25519 `signers` and the Secp256r1 `passkeys`.
    ///
    /// A key listed more than once counts once, and a key that is not a
    /// device counts for nothing.
    pub fn approvals(&self, signers: &[Pubkey], passkeys: &[[u8; PASSKEY_KEY_LEN]]) -> usize {
        self.devices
            .iter()
            .filter(|device| match device {
                Device::Ed25519(key) => signers.contains(key),
                Device::Secp256r1(key) => passkeys.contains(key),
            })
            .count()
    }

    /// Checks that `devices` holds 1 to [`MAX_DEVICES`] distinct devices and
    /// that `threshold` is 1 to [`max_approvals`] of them, at most
    /// [`MAX_THRESHOLD`].
    pub fn validate_devices(devices: &[Device], threshold: u8) -> Result<()> {
        require!(!devices.is_empty(), CustodyError::NoDevices);
        require!(devices.len() <= MAX_DEVICES, CustodyError::TooManyDevices);
        require!(is_distinct(devices), CustodyError::DuplicateDevice);
        require!(
            (1..=MAX_THRESHOLD).contains(&threshold)
                && usize::from(threshold) <= max_approvals(devices),
            CustodyError::InvalidThreshold
        );
        Ok(())
    }
}

/// Returns the most approvals `devices` can give one instruction: the
/// Secp256r1 devices up to [`MAX_PASSKEYS`] plus the Ed25519 devices up to
/// [`MAX_SIGNERS`].
pub fn max_approvals(devices: &[Device]) -> usize {
    let signers = devices
        .iter()
        .filter(|device| matches!(device, Device::Ed25519(_)))
        .count();
    (devices.len() - signers).min(MAX_PASSKEYS) + signers.min(MAX_SIGNERS)
}

/// Returns whether no item appears twice in `items`.
pub fn is_distinct<T: PartialEq>(items: &[T]) -> bool {
    (1..items.len()).all(|index| !items[index..].contains(&items[index - 1]))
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
    /// Amount the remaining cap is set to at issue, at renewal and at every
    /// refill.
    pub cap: u64,
    /// Amount left to spend.
    pub remaining: u64,
    /// Seconds after which the remaining cap refills to the cap. Zero never
    /// refills.
    pub period: i64,
    /// Unix timestamp at which the current period started.
    pub last_reset: i64,
    /// Unix timestamp after which the grant can no longer be spent.
    pub expires_at: i64,
    /// Allowed recipients. Empty allows any recipient. Always empty for a
    /// call grant, which cannot transfer.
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
    /// The per call cap must be greater than zero and at most the cap, the
    /// period zero or at least [`MIN_PERIOD`], the expiry in the future and
    /// the recipients at most [`MAX_RECIPIENTS`] distinct keys. The programs
    /// must be at most [`MAX_PROGRAMS`] distinct keys, none of them in
    /// [`FORBIDDEN_PROGRAMS`], and only a token grant may list any. A grant
    /// that lists programs lists no recipients.
    pub fn check_terms(&self, now: i64) -> Result<()> {
        require!(
            self.per_call_cap > 0 && self.per_call_cap <= self.cap,
            CustodyError::InvalidCap
        );
        require!(
            self.period == 0 || self.period >= MIN_PERIOD,
            CustodyError::InvalidPeriod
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
            self.programs.is_empty() || self.recipients.is_empty(),
            CustodyError::RecipientsNeedTransferGrant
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

    /// Refills the remaining cap to the cap when a whole period has passed
    /// since the last reset at unix timestamp `now`.
    ///
    /// With a period above zero and `now` at or after `last_reset + period`,
    /// the remaining cap is set to the cap and `last_reset` advances by the
    /// whole periods passed, so the periods stay aligned to the first one.
    pub fn refill(&mut self, now: i64) -> Result<()> {
        if self.period == 0 {
            return Ok(());
        }
        let elapsed = now
            .checked_sub(self.last_reset)
            .ok_or(CustodyError::Overflow)?;
        if elapsed < self.period {
            return Ok(());
        }
        let passed = self
            .period
            .checked_mul(elapsed / self.period)
            .ok_or(CustodyError::Overflow)?;
        self.last_reset = self
            .last_reset
            .checked_add(passed)
            .ok_or(CustodyError::Overflow)?;
        self.remaining = self.cap;
        Ok(())
    }

    /// Lowers the remaining cap by `amount` sent to `recipient` at unix
    /// timestamp `now`.
    ///
    /// The grant must be live. It then refills with [`Grant::refill`], and
    /// `amount` must be greater than zero and within both caps, and
    /// `recipient` must be listed when the list is not empty.
    pub fn spend(
        &mut self,
        account: &CustodyAccount,
        now: i64,
        amount: u64,
        recipient: &Pubkey,
    ) -> Result<()> {
        self.check_live(account, now)?;
        self.refill(now)?;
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

    /// Period of the refilling test grants.
    const PERIOD: i64 = 60;

    /// Returns an account at `generation`.
    fn account(generation: u64) -> CustodyAccount {
        CustodyAccount {
            owner: Pubkey::new_unique(),
            devices: vec![],
            threshold: 1,
            generation,
            next_grant_id: 0,
            nonce: 0,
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
            cap: 1,
            remaining: 1,
            period: 0,
            last_reset: 0,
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

    /// Returns a grant with a cap of 5 refilling every `period` seconds from
    /// timestamp 0, with nothing left.
    fn spent_grant(period: i64) -> Grant {
        Grant {
            cap: 5,
            remaining: 0,
            period,
            ..grant(0)
        }
    }

    #[test]
    fn refill_waits_for_whole_period() {
        let mut grant = spent_grant(PERIOD);

        grant.refill(PERIOD - 1).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (0, 0));
    }

    #[test]
    fn refill_at_exact_boundary() {
        let mut grant = spent_grant(PERIOD);

        grant.refill(PERIOD).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (5, PERIOD));
    }

    #[test]
    fn refill_skips_whole_periods() {
        let mut grant = spent_grant(PERIOD);

        grant.refill(3 * PERIOD + 7).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (5, 3 * PERIOD));
    }

    #[test]
    fn refill_never_happens_with_zero_period() {
        let mut grant = spent_grant(0);

        grant.refill(i64::MAX).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (0, 0));
    }

    #[test]
    fn refill_leaves_grant_unchanged_before_last_reset() {
        let mut grant = Grant {
            last_reset: PERIOD,
            ..spent_grant(PERIOD)
        };

        grant.refill(PERIOD - 1).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (0, PERIOD));
    }

    #[test]
    fn refill_does_not_raise_remaining_within_period() {
        let mut grant = spent_grant(PERIOD);
        grant.refill(PERIOD).expect("refill failed");
        grant.remaining = 2;

        grant.refill(2 * PERIOD - 1).expect("refill failed");

        assert_eq!((grant.remaining, grant.last_reset), (2, PERIOD));
    }

    #[test]
    fn spend_refills_before_cap_check() {
        let mut grant = Grant {
            per_call_cap: 5,
            ..spent_grant(PERIOD)
        };

        grant
            .spend(&account(0), PERIOD, 5, &Pubkey::new_unique())
            .expect("spend failed");

        assert_eq!((grant.remaining, grant.last_reset), (0, PERIOD));
    }

    #[test]
    fn check_terms_refuses_short_or_negative_period() {
        for period in [-1, 1, MIN_PERIOD - 1] {
            let grant = Grant { period, ..grant(0) };

            assert_eq!(
                grant.check_terms(0),
                Err(CustodyError::InvalidPeriod.into())
            );
        }
    }

    #[test]
    fn check_terms_accepts_zero_or_minimum_period() {
        for period in [0, MIN_PERIOD] {
            let grant = Grant { period, ..grant(0) };

            grant.check_terms(0).expect("check_terms failed");
        }
    }

    /// Returns `count` Ed25519 devices.
    fn signers(count: usize) -> Vec<Device> {
        (0..count)
            .map(|_| Device::Ed25519(Pubkey::new_unique()))
            .collect()
    }

    /// Returns `count` distinct Secp256r1 devices.
    fn passkeys(count: usize) -> Vec<Device> {
        (0..count)
            .map(|index| {
                Device::Secp256r1(
                    [u8::try_from(index).expect("too many passkeys"); PASSKEY_KEY_LEN],
                )
            })
            .collect()
    }

    /// Returns an account with `devices` needing `threshold` of them.
    fn devices_account(devices: Vec<Device>, threshold: u8) -> CustodyAccount {
        CustodyAccount {
            devices,
            threshold,
            ..account(0)
        }
    }

    /// Returns the key of `device`, an Ed25519 device.
    fn signer_key(device: &Device) -> Pubkey {
        match device {
            Device::Ed25519(key) => *key,
            Device::Secp256r1(_) => panic!("not an Ed25519 device"),
        }
    }

    /// Returns the key of `device`, a Secp256r1 device.
    fn passkey_key(device: &Device) -> [u8; PASSKEY_KEY_LEN] {
        match device {
            Device::Secp256r1(key) => *key,
            Device::Ed25519(_) => panic!("not a Secp256r1 device"),
        }
    }

    #[test]
    fn approvals_count_duplicate_device_once() {
        let account = devices_account(signers(3), 2);
        let device = signer_key(&account.devices[0]);

        assert_eq!(account.approvals(&[device, device], &[]), 1);
    }

    #[test]
    fn approvals_ignore_non_devices() {
        let account = devices_account(signers(3), 2);
        let signers = [signer_key(&account.devices[0]), Pubkey::new_unique()];

        assert_eq!(account.approvals(&signers, &[[9; PASSKEY_KEY_LEN]]), 1);
    }

    #[test]
    fn approvals_count_distinct_devices() {
        let account = devices_account(signers(3), 2);
        let signers = [
            signer_key(&account.devices[2]),
            signer_key(&account.devices[0]),
        ];

        assert_eq!(account.approvals(&signers, &[]), 2);
    }

    #[test]
    fn approvals_count_passkeys_with_signers() {
        let account = devices_account([signers(1), passkeys(2)].concat(), 3);
        let key = passkey_key(&account.devices[1]);
        let other = passkey_key(&account.devices[2]);

        assert_eq!(
            account.approvals(&[signer_key(&account.devices[0])], &[key, other, key]),
            3
        );
    }

    #[test]
    fn validate_devices_accepts_threshold_bounds() {
        for (devices, threshold) in [
            (signers(1), 1),
            (signers(2), 2),
            (signers(MAX_DEVICES), MAX_THRESHOLD),
            (passkeys(MAX_DEVICES), 1),
            ([signers(1), passkeys(2)].concat(), 2),
            (
                [signers(MAX_DEVICES - 2), passkeys(2)].concat(),
                MAX_THRESHOLD,
            ),
        ] {
            CustodyAccount::validate_devices(&devices, threshold).expect("validate_devices failed");
        }
    }

    #[test]
    fn validate_devices_refuses_threshold_out_of_bounds() {
        for (devices, threshold) in [
            (signers(1), 0),
            (signers(2), 3),
            (signers(MAX_DEVICES), MAX_THRESHOLD + 1),
            (passkeys(MAX_DEVICES), 2),
            ([signers(1), passkeys(2)].concat(), 3),
            (
                [signers(MAX_DEVICES - 2), passkeys(2)].concat(),
                MAX_THRESHOLD + 1,
            ),
        ] {
            assert_eq!(
                CustodyAccount::validate_devices(&devices, threshold),
                Err(CustodyError::InvalidThreshold.into())
            );
        }
    }

    #[test]
    fn validate_devices_refuses_duplicate_passkey() {
        let devices = [passkeys(1), passkeys(1)].concat();

        assert_eq!(
            CustodyAccount::validate_devices(&devices, 1),
            Err(CustodyError::DuplicateDevice.into())
        );
    }
}
