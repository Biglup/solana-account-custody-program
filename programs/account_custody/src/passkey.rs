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

//! Verification of passkey approvals.
//!
//! A passkey device approves an instruction with a WebAuthn assertion over
//! the instruction's challenge. The transaction carries a secp256r1
//! signature verification instruction that checks the assertion's
//! signature. This module reads that instruction and the approved
//! instruction through the instructions sysvar, takes the approving key
//! and the authenticator data from the verified signature, and checks that
//! the verified message and the challenge are the ones of the approval and
//! that the approval is still valid.

use anchor_lang::{
    prelude::*,
    solana_program::instruction::{get_stack_height, Instruction, TRANSACTION_LEVEL_STACK_HEIGHT},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use solana_instructions_sysvar::{load_current_index_checked, load_instruction_at_checked};
use solana_sdk_ids::secp256r1_program;
use solana_sha256_hasher::{hash, hashv};

use crate::{
    constants::{MAX_APPROVAL_AGE, PASSKEY_DOMAIN, PASSKEY_KEY_LEN},
    errors::CustodyError,
};

/// Offset of the signature offsets in a secp256r1 instruction, after the
/// signature count and a padding byte.
const OFFSETS_START: usize = 2;

/// Length of the offsets of one signature: seven little endian `u16`.
const OFFSETS_LEN: usize = 14;

/// Length of the client data hash that ends a signed WebAuthn message.
const CLIENT_DATA_HASH_LEN: usize = 32;

/// Shortest authenticator data: the relying party id hash, the flags and
/// the signature counter.
const AUTHENTICATOR_DATA_MIN_LEN: usize = 37;

/// Offset of the flags in the authenticator data.
const FLAGS_INDEX: usize = 32;

/// User present flag of the authenticator data.
const USER_PRESENT: u8 = 0x01;

/// WebAuthn type of an assertion.
const ASSERTION_TYPE: &[u8] = b"webauthn.get";

/// Challenge flag of an account whose signature the transaction requires.
const SIGNER: u8 = 0x01;

/// Challenge flag of an account the transaction locks as writable.
const WRITABLE: u8 = 0x02;

/// An approval of an instruction by a passkey device.
///
/// The approving device is the key its secp256r1 instruction verifies,
/// and the authenticator data is the part of the verified message before
/// the client data hash, so neither is repeated here.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct PasskeyApproval {
    /// Client data JSON of the WebAuthn assertion.
    pub client_data_json: Vec<u8>,
    /// Index in the transaction of the secp256r1 instruction that verifies
    /// the assertion's signature.
    pub precompile_index: u8,
    /// Unix timestamp after which the approval is no longer valid.
    pub valid_until: i64,
}

/// Verifies `passkeys`, the approvals of the current instruction on
/// `account` at `nonce`, and returns their keys.
///
/// The program must run at the transaction's top level, not through a
/// call from a program, and the instruction the instructions sysvar shows
/// as current must be one of this program (`PasskeyNotTopLevel`). Each
/// approval must be valid now, with a `valid_until` not passed
/// (`PasskeyExpired`) and at most [`MAX_APPROVAL_AGE`] seconds ahead
/// (`PasskeyValidityTooLong`), and pass [`verify`] with its
/// [`challenge`].
pub(crate) fn verify_all(
    instructions_sysvar: &AccountInfo,
    account: &Pubkey,
    nonce: u64,
    passkeys: &[PasskeyApproval],
) -> Result<Vec<[u8; PASSKEY_KEY_LEN]>> {
    require_eq!(
        get_stack_height(),
        TRANSACTION_LEVEL_STACK_HEIGHT,
        CustodyError::PasskeyNotTopLevel
    );
    let index = load_current_index_checked(instructions_sysvar)?;
    let current = load_instruction_at_checked(usize::from(index), instructions_sysvar)?;
    require_keys_eq!(
        current.program_id,
        crate::ID,
        CustodyError::PasskeyNotTopLevel
    );
    let now = Clock::get()?.unix_timestamp;
    let latest = now
        .checked_add(MAX_APPROVAL_AGE)
        .ok_or(CustodyError::Overflow)?;
    passkeys
        .iter()
        .map(|approval| {
            require!(now <= approval.valid_until, CustodyError::PasskeyExpired);
            require!(
                approval.valid_until <= latest,
                CustodyError::PasskeyValidityTooLong
            );
            let challenge = challenge(account, nonce, approval.valid_until, &current, passkeys)?;
            verify(instructions_sysvar, approval, &challenge)
        })
        .collect()
}

/// Returns the challenge a passkey signs to approve `instruction` on
/// `account` at `nonce` until `valid_until`, given the `passkeys` it
/// carries.
///
/// The challenge is the base64url encoding, without padding, of the SHA-256
/// of [`PASSKEY_DOMAIN`], the program id, `account`, `nonce` as a little
/// endian `u64`, `valid_until` as a little endian `i64`, the SHA-256 of the
/// instruction's accounts and the SHA-256 of the instruction data without
/// its trailing borsh encoded `passkeys` argument. Each account, in order,
/// adds its 32 byte key and a flags byte with [`SIGNER`] and [`WRITABLE`]
/// as the instructions sysvar shows them. Data that does not end with the
/// `passkeys` argument fails with `PasskeyChallengeMismatch`.
fn challenge(
    account: &Pubkey,
    nonce: u64,
    valid_until: i64,
    instruction: &Instruction,
    passkeys: &[PasskeyApproval],
) -> Result<String> {
    let mut suffix = Vec::new();
    passkeys.serialize(&mut suffix)?;
    let data = instruction
        .data
        .strip_suffix(suffix.as_slice())
        .ok_or(CustodyError::PasskeyChallengeMismatch)?;
    let accounts: Vec<u8> = instruction
        .accounts
        .iter()
        .flat_map(|meta| {
            let flags =
                (SIGNER * u8::from(meta.is_signer)) | (WRITABLE * u8::from(meta.is_writable));
            meta.pubkey.to_bytes().into_iter().chain([flags])
        })
        .collect();
    let digest = hashv(&[
        PASSKEY_DOMAIN,
        crate::ID.as_ref(),
        account.as_ref(),
        &nonce.to_le_bytes(),
        &valid_until.to_le_bytes(),
        &hash(&accounts).to_bytes(),
        &hash(data).to_bytes(),
    ]);
    Ok(URL_SAFE_NO_PAD.encode(digest.to_bytes()))
}

/// Verifies `approval` against `challenge` and returns the approving key.
///
/// The instruction at `precompile_index` must be a secp256r1 instruction
/// (`PasskeyPrecompileMissing`) that passes [`signed_key_and_message`]. Its
/// key is the approving key. Its message must end with the SHA-256 of the
/// client data (`PasskeyMessageMismatch`), and what precedes it is the
/// authenticator data, which must hold at least
/// [`AUTHENTICATOR_DATA_MIN_LEN`] bytes and have the user present flag
/// (`PasskeyUserNotPresent`). The client data must have a `type` of
/// `webauthn.get` (`PasskeyClientDataInvalid`) and a `challenge` equal to
/// `challenge` (`PasskeyChallengeMismatch`).
fn verify(
    instructions_sysvar: &AccountInfo,
    approval: &PasskeyApproval,
    challenge: &str,
) -> Result<[u8; PASSKEY_KEY_LEN]> {
    let precompile =
        load_instruction_at_checked(usize::from(approval.precompile_index), instructions_sysvar)
            .ok()
            .filter(|instruction| instruction.program_id == secp256r1_program::ID)
            .ok_or(CustodyError::PasskeyPrecompileMissing)?;
    let (key, message) =
        signed_key_and_message(&precompile.data, u16::from(approval.precompile_index))?;
    let (authenticator_data, client_data_hash) =
        message.split_at(message.len().saturating_sub(CLIENT_DATA_HASH_LEN));
    require!(
        client_data_hash == hash(&approval.client_data_json).as_ref(),
        CustodyError::PasskeyMessageMismatch
    );
    require!(
        authenticator_data.len() >= AUTHENTICATOR_DATA_MIN_LEN
            && authenticator_data[FLAGS_INDEX] & USER_PRESENT != 0,
        CustodyError::PasskeyUserNotPresent
    );
    require!(
        string_field(&approval.client_data_json, "type")? == ASSERTION_TYPE,
        CustodyError::PasskeyClientDataInvalid
    );
    require!(
        string_field(&approval.client_data_json, "challenge")? == challenge.as_bytes(),
        CustodyError::PasskeyChallengeMismatch
    );
    Ok(key)
}

/// Returns the public key and the message of the one signature verified by
/// the secp256r1 instruction at `index` whose data is `data`.
///
/// The instruction must verify exactly one signature, and its signature,
/// key and message must all lie in its own data: each instruction index of
/// the offsets must be `u16::MAX` or `index`. Anything else fails with
/// `PasskeyPrecompileInvalid`.
fn signed_key_and_message(data: &[u8], index: u16) -> Result<([u8; PASSKEY_KEY_LEN], &[u8])> {
    let offsets: Vec<u16> = data
        .get(OFFSETS_START..OFFSETS_START + OFFSETS_LEN)
        .ok_or(CustodyError::PasskeyPrecompileInvalid)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| u16::from_le_bytes(*bytes))
        .collect();
    let [_, signature_index, key_offset, key_index, message_offset, message_size, message_index] =
        offsets[..]
    else {
        return err!(CustodyError::PasskeyPrecompileInvalid);
    };
    require!(
        data[0] == 1
            && [signature_index, key_index, message_index]
                .iter()
                .all(|instruction| *instruction == u16::MAX || *instruction == index),
        CustodyError::PasskeyPrecompileInvalid
    );
    let key = slice(data, key_offset, PASSKEY_KEY_LEN)?
        .try_into()
        .map_err(|_| CustodyError::PasskeyPrecompileInvalid)?;
    let message = slice(data, message_offset, usize::from(message_size))?;
    Ok((key, message))
}

/// Returns the `len` bytes of `data` at `offset`.
fn slice(data: &[u8], offset: u16, len: usize) -> Result<&[u8]> {
    let start = usize::from(offset);
    Ok(data
        .get(start..start + len)
        .ok_or(CustodyError::PasskeyPrecompileInvalid)?)
}

/// Returns the value of the string field `name` of the client data `json`.
///
/// The field must appear exactly once, as `"name":"` with no whitespace,
/// right after `{` or `,`, and its value must end with a `"` and hold no
/// backslash. Anything else is ambiguous and fails with
/// `PasskeyClientDataInvalid`.
fn string_field<'a>(json: &'a [u8], name: &str) -> Result<&'a [u8]> {
    let pattern = format!("\"{name}\":\"");
    let mut starts = json
        .windows(pattern.len())
        .enumerate()
        .filter(|(_, window)| *window == pattern.as_bytes())
        .map(|(start, _)| start);
    let (Some(start), None) = (starts.next(), starts.next()) else {
        return err!(CustodyError::PasskeyClientDataInvalid);
    };
    require!(
        start > 0 && matches!(json[start - 1], b'{' | b','),
        CustodyError::PasskeyClientDataInvalid
    );
    let rest = &json[start + pattern.len()..];
    let value = rest
        .iter()
        .position(|byte| *byte == b'"')
        .map(|end| &rest[..end])
        .ok_or(CustodyError::PasskeyClientDataInvalid)?;
    require!(
        !value.contains(&b'\\'),
        CustodyError::PasskeyClientDataInvalid
    );
    Ok(value)
}

#[cfg(test)]
mod tests {
    use anchor_lang::solana_program::instruction::AccountMeta;

    use super::*;

    /// Client data of a browser assertion with challenge `abc`.
    const CLIENT_DATA: &[u8] =
        br#"{"type":"webauthn.get","challenge":"abc","origin":"https://wallet.example","crossOrigin":false}"#;

    /// Returns the error of `result`.
    fn error_of<T: std::fmt::Debug>(result: Result<T>) -> Error {
        result.expect_err("expected an error")
    }

    #[test]
    fn string_field_reads_type_and_challenge() {
        assert_eq!(
            string_field(CLIENT_DATA, "type").expect("no type"),
            b"webauthn.get"
        );
        assert_eq!(
            string_field(CLIENT_DATA, "challenge").expect("no challenge"),
            b"abc"
        );
    }

    #[test]
    fn string_field_refuses_ambiguous_json() {
        let cases: [&[u8]; 7] = [
            br#"{"type":"webauthn.get"}"#,
            br#"{"challenge":"abc","challenge":"abd"}"#,
            br#"{"challenge": "abc"}"#,
            br#"{"challenge":"ab\"c"}"#,
            br#"{"challenge":"abc"#,
            br#"{"x":{"y":1}"challenge":"abc"}"#,
            br#""challenge":"abc""#,
        ];

        for json in cases {
            assert_eq!(
                error_of(string_field(json, "challenge")),
                CustodyError::PasskeyClientDataInvalid.into(),
                "{}",
                String::from_utf8_lossy(json)
            );
        }
    }

    #[test]
    fn string_field_ignores_escaped_key_in_value() {
        let json = br#"{"origin":"\"challenge\":\"x","challenge":"abc"}"#;

        assert_eq!(
            string_field(json, "challenge").expect("no challenge"),
            b"abc"
        );
    }

    /// Returns an approval with `client_data_json` and no other content.
    fn approval(client_data_json: &[u8]) -> PasskeyApproval {
        PasskeyApproval {
            client_data_json: client_data_json.to_vec(),
            precompile_index: 0,
            valid_until: 0,
        }
    }

    /// Returns an instruction of this program with `data` and two accounts.
    fn instruction(data: Vec<u8>) -> Instruction {
        Instruction {
            program_id: crate::ID,
            accounts: vec![
                AccountMeta::new(Pubkey::new_from_array([1; 32]), true),
                AccountMeta::new_readonly(Pubkey::new_from_array([2; 32]), false),
            ],
            data,
        }
    }

    #[test]
    fn challenge_hashes_domain_account_nonce_validity_accounts_flags_and_stripped_data() {
        let account = Pubkey::new_from_array([3; 32]);
        let passkeys = vec![approval(CLIENT_DATA)];
        let mut data = vec![7, 8, 9];
        passkeys.serialize(&mut data).expect("serialize failed");
        let expected = hashv(&[
            b"solana-account-custody",
            crate::ID.as_ref(),
            &[3; 32],
            &5u64.to_le_bytes(),
            &600i64.to_le_bytes(),
            &hashv(&[&[1; 32], &[SIGNER | WRITABLE], &[2; 32], &[0]]).to_bytes(),
            &hash(&[7, 8, 9]).to_bytes(),
        ]);

        let challenge =
            challenge(&account, 5, 600, &instruction(data), &passkeys).expect("no challenge");

        assert_eq!(challenge, URL_SAFE_NO_PAD.encode(expected.to_bytes()));
        assert_eq!(challenge.len(), 43);
    }

    #[test]
    fn challenge_matches_test_vector() {
        let account = Pubkey::new_from_array([3; 32]);
        let data = vec![7, 8, 9, 0, 0, 0, 0];

        let challenge =
            challenge(&account, 5, 1_700_000_000, &instruction(data), &[]).expect("no challenge");

        assert_eq!(challenge, "qEny_XD7573kxUwJDfWjQS52w0A-NxIvHD1D5SaXR28");
    }

    #[test]
    fn challenge_changes_with_nonce_validity_accounts_and_flags() {
        let account = Pubkey::new_from_array([3; 32]);
        let data = vec![7, 8, 9, 0, 0, 0, 0];
        let base =
            challenge(&account, 0, 0, &instruction(data.clone()), &[]).expect("no challenge");
        let mut moved = instruction(data.clone());
        moved.accounts.swap(0, 1);
        let mut readonly = instruction(data.clone());
        readonly.accounts[0].is_writable = false;
        let mut unsigned = instruction(data.clone());
        unsigned.accounts[0].is_signer = false;

        assert_ne!(
            challenge(&account, 1, 0, &instruction(data.clone()), &[]).expect("no challenge"),
            base
        );
        assert_ne!(
            challenge(&account, 0, 1, &instruction(data), &[]).expect("no challenge"),
            base
        );
        for changed in [moved, readonly, unsigned] {
            assert_ne!(
                challenge(&account, 0, 0, &changed, &[]).expect("no challenge"),
                base
            );
        }
    }

    #[test]
    fn challenge_refuses_data_without_passkeys_suffix() {
        let account = Pubkey::new_from_array([3; 32]);
        let passkeys = vec![approval(CLIENT_DATA)];

        assert_eq!(
            error_of(challenge(
                &account,
                0,
                0,
                &instruction(vec![7, 8, 9]),
                &passkeys
            )),
            CustodyError::PasskeyChallengeMismatch.into()
        );
    }

    /// Returns secp256r1 instruction data verifying one signature, with the
    /// signature, key and message found in the instruction at `index`.
    fn precompile_data(index: u16) -> Vec<u8> {
        let offsets = [16u16, index, 80, index, 113, 3, index];
        let mut data = vec![1, 0];
        data.extend(offsets.iter().flat_map(|value| value.to_le_bytes()));
        data.extend([0; 64]);
        data.extend([2; PASSKEY_KEY_LEN]);
        data.extend([4, 5, 6]);
        data
    }

    #[test]
    fn signed_key_and_message_reads_own_data() {
        for index in [u16::MAX, 1] {
            let data = precompile_data(index);

            let (key, message) = signed_key_and_message(&data, 1).expect("invalid precompile");

            assert_eq!((key, message), ([2; PASSKEY_KEY_LEN], &[4, 5, 6][..]));
        }
    }

    #[test]
    fn signed_key_and_message_refuses_other_instruction_or_count() {
        let mut two_signatures = precompile_data(u16::MAX);
        two_signatures[0] = 2;
        let mut short_message = precompile_data(u16::MAX);
        short_message.truncate(114);

        for data in [
            precompile_data(0),
            two_signatures,
            short_message,
            vec![1, 0],
        ] {
            assert_eq!(
                error_of(signed_key_and_message(&data, 1)),
                CustodyError::PasskeyPrecompileInvalid.into()
            );
        }
    }
}
