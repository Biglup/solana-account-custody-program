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

//! Tests for passkey devices.
//!
//! A passkey device approves an instruction with a WebAuthn assertion over
//! the instruction's challenge, and a secp256r1 instruction of the same
//! transaction verifies the assertion's signature. Each test builds real
//! P-256 signatures, authenticator data and client data.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{
    instruction, CustodyAccount, CustodyError, Device, Grant, IssueGrantParams, PasskeyApproval,
    RenewGrantParams, ID as PROGRAM_ID, MAX_APPROVAL_AGE, MAX_DEVICES, MAX_PASSKEYS, MAX_PROGRAMS,
    MAX_RECIPIENTS, MAX_THRESHOLD, PASSKEY_DOMAIN, PASSKEY_KEY_LEN,
};
use anchor_lang::{
    prelude::Pubkey,
    solana_program::instruction::{error::InstructionError, AccountMeta, Instruction},
    AnchorSerialize, InstructionData,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use p256::ecdsa::{signature::Signer as _, Signature, SigningKey};
use solana_compute_budget_interface::ComputeBudgetInstruction;
use solana_instructions_sysvar::ID as INSTRUCTIONS_SYSVAR_ID;
use solana_keypair::Keypair;
use solana_message::VersionedMessage;
use solana_packet::PACKET_DATA_SIZE;
use solana_precompile_error::PrecompileError;
use solana_sdk_ids::secp256r1_program;
use solana_sha256_hasher::{hash, hashv};
use solana_signer::Signer;
use solana_stake_interface::state::StakeStateV2;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

/// Lamports deposited to the vault.
const DEPOSIT: u64 = 1_000_000_000;

/// Lamports moved by each withdrawal, enough to fund a new account.
const AMOUNT: u64 = 10_000_000;

/// Lamports staked by a passkey approved `stake_sol`, at least the stake
/// program's minimum delegation.
const STAKE: u64 = 2 * DEPOSIT;

/// Seconds an approval stays valid after it is made.
const VALIDITY: i64 = 120;

/// User present flag of the authenticator data.
const USER_PRESENT: u8 = 0x01;

/// Extension data flag of the authenticator data.
const EXTENSION_DATA: u8 = 0x80;

/// Challenge flag of an account whose signature the transaction requires.
const SIGNER: u8 = 0x01;

/// Challenge flag of an account the transaction locks as writable.
const WRITABLE: u8 = 0x02;

/// Offset of the signature offsets in a secp256r1 instruction.
const OFFSETS_START: usize = 2;

/// Length of the offsets of one signature in a secp256r1 instruction.
const OFFSETS_LEN: usize = 14;

/// Length of a secp256r1 signature.
const SIGNATURE_LEN: usize = 64;

/// Length of the borsh encoding of an empty `passkeys` argument.
const NO_PASSKEYS_LEN: usize = 4;

/// Origin of the site that requests the assertions.
const ORIGIN: &str = "https://wallet.example.com";

/// Field Chrome may add to the client data of an assertion.
const CHROME_FIELD: &str = r#","other_keys_can_be_added_here":"do not compare clientDataJSON against a template. See https://goo.gl/yabPex""#;

/// A passkey device, a P-256 signing key.
struct Passkey(SigningKey);

impl Passkey {
    /// Returns the passkey derived from `seed`.
    fn new(seed: &str) -> Self {
        let secret = hash(seed.as_bytes()).to_bytes();
        Self(SigningKey::from_slice(&secret).expect("invalid P-256 key"))
    }

    /// Returns the compressed public key.
    fn key(&self) -> [u8; PASSKEY_KEY_LEN] {
        self.0
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes()
            .try_into()
            .expect("key is not compressed")
    }

    /// Returns the passkey as a device.
    fn device(&self) -> Device {
        Device::Secp256r1(self.key())
    }

    /// Signs `message` with a low S signature, as the precompile requires.
    fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_LEN] {
        let signature: Signature = self.0.sign(message);
        signature
            .normalize_s()
            .unwrap_or(signature)
            .to_bytes()
            .as_slice()
            .try_into()
            .expect("signature is not 64 bytes")
    }
}

/// An account of an owner and a passkey, with [`DEPOSIT`] lamports in its
/// vault.
struct PasskeyAccount {
    /// Owner, an Ed25519 device.
    owner: Keypair,
    /// The passkey device.
    passkey: Passkey,
    /// Pays the fees of passkey transactions. Not a device.
    payer: Keypair,
    /// Address of the account.
    address: Pubkey,
    /// Vault of the account.
    vault: Pubkey,
}

/// Creates an account of an owner and a passkey needing `threshold` of them.
fn passkey_account(svm: &mut LiteSVM, threshold: u8) -> PasskeyAccount {
    let owner = funded_keypair(svm);
    let passkey = Passkey::new("passkey");
    let devices = vec![Device::Ed25519(owner.pubkey()), passkey.device()];
    let address = create_account(svm, &owner, devices, threshold);
    let vault = vault_pda(&address).0;
    transfer_sol(svm, &owner, &vault, DEPOSIT);
    PasskeyAccount {
        owner,
        passkey,
        payer: funded_keypair(svm),
        address,
        vault,
    }
}

/// Returns the nonce of the account at `address`.
fn nonce(svm: &LiteSVM, address: &Pubkey) -> u64 {
    fetch::<CustodyAccount>(svm, address).nonce
}

/// Returns `ix` with no signer in its device slot.
fn without_device(mut ix: Instruction) -> Instruction {
    ix.accounts[0] = AccountMeta::new_readonly(PROGRAM_ID, false);
    ix
}

/// Builds a `withdraw_sol` of `amount` lamports to `destination` with no
/// device signer.
fn withdraw_ix(account: &PasskeyAccount, destination: &Pubkey, amount: u64) -> Instruction {
    without_device(withdraw_sol_ix(
        &account.owner.pubkey(),
        &account.address,
        destination,
        amount,
    ))
}

/// Returns the flags the instructions sysvar shows for `key` in a
/// transaction of `ix` paid by `payer`: [`SIGNER`] when the transaction
/// needs its signature and [`WRITABLE`] when it locks it as writable.
fn account_flags(ix: &Instruction, payer: &Pubkey, key: &Pubkey) -> u8 {
    let is_payer = key == payer;
    let metas = || ix.accounts.iter().filter(|meta| meta.pubkey == *key);
    let signer = is_payer || metas().any(|meta| meta.is_signer);
    let writable = is_payer || metas().any(|meta| meta.is_writable);
    (SIGNER * u8::from(signer)) | (WRITABLE * u8::from(writable))
}

/// Returns the challenge of `ix`, built with no passkeys, on `account` at
/// `nonce` for an approval valid until `valid_until`, as a client computes
/// it for a transaction paid by `payer`.
fn challenge(
    account: &Pubkey,
    nonce: u64,
    valid_until: i64,
    ix: &Instruction,
    payer: &Pubkey,
) -> String {
    let data = &ix.data[..ix.data.len() - NO_PASSKEYS_LEN];
    let accounts: Vec<u8> = ix
        .accounts
        .iter()
        .flat_map(|meta| {
            let flags = account_flags(ix, payer, &meta.pubkey);
            meta.pubkey.to_bytes().into_iter().chain([flags])
        })
        .collect();
    let digest = hashv(&[
        PASSKEY_DOMAIN,
        PROGRAM_ID.as_ref(),
        account.as_ref(),
        &nonce.to_le_bytes(),
        &valid_until.to_le_bytes(),
        &hash(&accounts).to_bytes(),
        &hash(data).to_bytes(),
    ]);
    URL_SAFE_NO_PAD.encode(digest.to_bytes())
}

/// What an assertion holds besides its challenge.
#[derive(Clone, Copy)]
struct Assertion<'a> {
    /// WebAuthn type of the client data.
    kind: &'a str,
    /// Flags of the authenticator data.
    flags: u8,
    /// Extension data at the end of the authenticator data.
    extensions: &'a [u8],
    /// Unix timestamp after which the approval is no longer valid.
    valid_until: i64,
    /// Origin of the client data.
    origin: &'a str,
    /// Top origin of the client data, set when the assertion was made in a
    /// cross origin frame.
    top_origin: Option<&'a str>,
    /// Text appended to the client data before its closing brace.
    extra: &'a str,
}

impl Assertion<'_> {
    /// Returns a user present assertion of [`ORIGIN`] valid until
    /// `valid_until`.
    fn until(valid_until: i64) -> Self {
        Self {
            kind: "webauthn.get",
            flags: USER_PRESENT,
            extensions: &[],
            valid_until,
            origin: ORIGIN,
            top_origin: None,
            extra: "",
        }
    }
}

/// Returns the authenticator data and the client data of `assertion` over
/// `challenge`.
fn assertion_data(assertion: Assertion, challenge: &str) -> (Vec<u8>, Vec<u8>) {
    let mut authenticator_data = hash(b"wallet.example.com").to_bytes().to_vec();
    authenticator_data.extend([assertion.flags, 0, 0, 0, 1]);
    authenticator_data.extend(assertion.extensions);
    let cross_origin = match assertion.top_origin {
        Some(top_origin) => format!(r#"true,"topOrigin":"{top_origin}""#),
        None => "false".to_owned(),
    };
    let client_data_json = format!(
        r#"{{"type":"{}","challenge":"{challenge}","origin":"{}","crossOrigin":{cross_origin}{}}}"#,
        assertion.kind, assertion.origin, assertion.extra
    );
    (authenticator_data, client_data_json.into_bytes())
}

/// Returns the message a passkey signs for `authenticator_data` and
/// `client_data_json`.
fn signed_message(authenticator_data: &[u8], client_data_json: &[u8]) -> Vec<u8> {
    [authenticator_data, &hash(client_data_json).to_bytes()].concat()
}

/// A signature a secp256r1 instruction verifies.
struct Verified<'a> {
    /// Compressed public key.
    key: &'a [u8; PASSKEY_KEY_LEN],
    /// Low S signature.
    signature: &'a [u8; SIGNATURE_LEN],
    /// Signed message.
    message: &'a [u8],
}

/// Builds a secp256r1 instruction, naming itself with `u16::MAX`, that
/// verifies the signature of `message` by `passkey`.
fn signed_precompile_ix(passkey: &Passkey, message: &[u8]) -> Instruction {
    precompile_ix(
        &[Verified {
            key: &passkey.key(),
            signature: &passkey.sign(message),
            message,
        }],
        u16::MAX,
    )
}

/// Builds a secp256r1 instruction that verifies `signatures`, each with its
/// signature, key and message in the instruction's data, and each offset
/// naming instruction `instruction_index`.
fn precompile_ix(signatures: &[Verified], instruction_index: u16) -> Instruction {
    let count = u8::try_from(signatures.len()).expect("too many signatures");
    let mut offsets = Vec::new();
    let mut body = Vec::new();
    let mut offset = OFFSETS_START + OFFSETS_LEN * signatures.len();
    for verified in signatures {
        let signature_offset = offset;
        let key_offset = signature_offset + SIGNATURE_LEN;
        let message_offset = key_offset + PASSKEY_KEY_LEN;
        offset = message_offset + verified.message.len();
        offsets.extend(
            [
                signature_offset,
                usize::from(instruction_index),
                key_offset,
                usize::from(instruction_index),
                message_offset,
                verified.message.len(),
                usize::from(instruction_index),
            ]
            .map(|value| u16::try_from(value).expect("offset out of range"))
            .iter()
            .flat_map(|value| value.to_le_bytes()),
        );
        body.extend(verified.signature);
        body.extend(verified.key);
        body.extend(verified.message);
    }
    Instruction {
        program_id: secp256r1_program::ID,
        accounts: vec![],
        data: [vec![count, 0], offsets, body].concat(),
    }
}

/// Returns `ix`, built with no passkeys, carrying `approvals` instead.
fn with_passkeys(mut ix: Instruction, approvals: Vec<PasskeyApproval>) -> Instruction {
    ix.data.truncate(ix.data.len() - NO_PASSKEYS_LEN);
    approvals
        .serialize(&mut ix.data)
        .expect("serialization failed");
    ix
}

/// A passkey approval and the secp256r1 instruction that verifies it.
struct Approval {
    /// The secp256r1 instruction, to place at the approval's precompile index.
    precompile: Instruction,
    /// The approval, carried by the approved instruction.
    approval: PasskeyApproval,
    /// The message the passkey signed.
    message: Vec<u8>,
}

/// Has `passkey` approve `ix` on `account` at `nonce` with `assertion`, for
/// a transaction paid by `payer`, verified at transaction index 0.
fn passkey_approval_with(
    passkey: &Passkey,
    account: &Pubkey,
    nonce: u64,
    ix: &Instruction,
    payer: &Pubkey,
    assertion: Assertion,
) -> Approval {
    let (authenticator_data, client_data_json) = assertion_data(
        assertion,
        &challenge(account, nonce, assertion.valid_until, ix, payer),
    );
    let message = signed_message(&authenticator_data, &client_data_json);
    Approval {
        precompile: signed_precompile_ix(passkey, &message),
        approval: PasskeyApproval {
            client_data_json,
            precompile_index: 0,
            valid_until: assertion.valid_until,
        },
        message,
    }
}

/// Has the passkey of `account` approve `ix` at `nonce` with a user present
/// assertion valid for [`VALIDITY`] seconds from the clock of `svm`, for a
/// transaction paid by the account's payer, verified at transaction index
/// 0.
fn passkey_approval(
    svm: &LiteSVM,
    account: &PasskeyAccount,
    nonce: u64,
    ix: &Instruction,
) -> Approval {
    passkey_approval_with(
        &account.passkey,
        &account.address,
        nonce,
        ix,
        &account.payer.pubkey(),
        Assertion::until(now(svm) + VALIDITY),
    )
}

/// Sends the secp256r1 instruction of `approval` then `ix` carrying it,
/// paid by `payer`.
fn send_approved(
    svm: &mut LiteSVM,
    payer: &Keypair,
    ix: Instruction,
    approval: Approval,
) -> TransactionResult {
    let ix = with_passkeys(ix, vec![approval.approval]);
    send(svm, &[approval.precompile, ix], payer, &[])
}

#[test]
fn passkey_approves_withdraw_sol() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let ix = withdraw_ix(&account, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &destination), AMOUNT);
    assert_eq!(balance(&svm, &account.vault), DEPOSIT - AMOUNT);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn passkey_alone_controls_account() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let devices = vec![account.passkey.device()];
    let ix = without_device(set_devices_ix(
        &account.owner.pubkey(),
        &account.address,
        devices.clone(),
        1,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);
    send_approved(&mut svm, &account.payer, ix, approval).expect("set_devices failed");
    let destination = Pubkey::new_unique();
    let ix = withdraw_ix(&account, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &account, 1, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("withdraw_sol failed");

    let stored: CustodyAccount = fetch(&svm, &account.address);
    assert_eq!(stored.devices, devices);
    assert_eq!(stored.nonce, 2);
    assert_eq!(balance(&svm, &destination), AMOUNT);
    let ix = withdraw_sol_ix(
        &account.owner.pubkey(),
        &account.address,
        &destination,
        AMOUNT,
    );
    assert_custody_error(
        send(&mut svm, &[ix], &account.owner, &[]),
        CustodyError::NotDevice,
    );
}

#[test]
fn passkey_and_signer_reach_threshold() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 2);
    let owner = account.owner.pubkey();
    let ix = withdraw_sol_ix(&owner, &account.address, &owner, AMOUNT);
    assert_custody_error(
        send(&mut svm, std::slice::from_ref(&ix), &account.owner, &[]),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(nonce(&svm, &account.address), 0);
    let assertion = Assertion::until(now(&svm) + VALIDITY);
    let approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        0,
        &ix,
        &owner,
        assertion,
    );

    send_approved(&mut svm, &account.owner, ix, approval).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &account.vault), DEPOSIT - AMOUNT);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn passkey_alone_misses_threshold() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 2);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn passkey_revokes_all_grants_under_threshold() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 2);
    let ix = without_device(revoke_all_grants_ix(
        &account.owner.pubkey(),
        &account.address,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("revoke_all_grants failed");

    let stored: CustodyAccount = fetch(&svm, &account.address);
    assert_eq!((stored.generation, stored.nonce), (1, 1));
}

#[test]
fn refuses_wrong_challenge() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let signed = withdraw_ix(&account, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &signed);
    let ix = withdraw_ix(&account, &destination, 2 * AMOUNT);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_changed_accounts() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let signed = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &signed);
    let ix = withdraw_ix(&account, &account.payer.pubkey(), AMOUNT);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_changed_account_flags() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 2);
    let destination = Pubkey::new_unique();
    let ix = withdraw_sol_ix(
        &account.owner.pubkey(),
        &account.address,
        &destination,
        AMOUNT,
    );
    let approval = passkey_approval(&svm, &account, 0, &ix);

    assert_custody_error(
        send_approved(&mut svm, &account.owner, ix, approval),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_approval_for_another_account() {
    let mut svm = setup();
    let first = passkey_account(&mut svm, 1);
    let second = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let signed = withdraw_ix(&first, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &first, 0, &signed);
    let ix = withdraw_ix(&second, &destination, AMOUNT);

    assert_custody_error(
        send_approved(&mut svm, &second.payer, ix, approval),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(balance(&svm, &second.vault), DEPOSIT);
}

#[test]
fn refuses_replayed_nonce() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let ix = withdraw_ix(&account, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);
    let ixs = [
        approval.precompile.clone(),
        with_passkeys(ix, vec![approval.approval]),
    ];
    send(&mut svm, &ixs, &account.payer, &[]).expect("withdraw_sol failed");

    assert_custody_error(
        send(&mut svm, &ixs, &account.payer, &[]),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(balance(&svm, &destination), AMOUNT);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn refuses_missing_precompile() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);

    for precompile_index in [0, 1] {
        let mut approval = passkey_approval(&svm, &account, 0, &ix).approval;
        approval.precompile_index = precompile_index;
        let ix = with_passkeys(ix.clone(), vec![approval]);

        assert_custody_error(
            send(&mut svm, &[ix], &account.payer, &[]),
            CustodyError::PasskeyPrecompileMissing,
        );
    }
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_message_offsets_into_another_instruction() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let pointing = precompile_ix(
        &[Verified {
            key: &account.passkey.key(),
            signature: &account.passkey.sign(&approval.message),
            message: &approval.message,
        }],
        0,
    );
    approval.approval.precompile_index = 1;
    let ixs = [
        approval.precompile,
        pointing,
        with_passkeys(ix, vec![approval.approval]),
    ];

    assert_custody_error(
        send(&mut svm, &ixs, &account.payer, &[]),
        CustodyError::PasskeyPrecompileInvalid,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_user_present_flag_unset() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let assertion = Assertion {
        flags: 0,
        ..Assertion::until(now(&svm) + VALIDITY)
    };
    let approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        0,
        &ix,
        &account.payer.pubkey(),
        assertion,
    );

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyUserNotPresent,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_short_authenticator_data() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let message = [&approval.message[..36], &approval.message[37..]].concat();
    approval.precompile = signed_precompile_ix(&account.passkey, &message);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyUserNotPresent,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_message_of_client_data_hash_only() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let message = &approval.message[approval.message.len() - 32..];
    approval.precompile = signed_precompile_ix(&account.passkey, message);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyUserNotPresent,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn runtime_refuses_authenticator_data_changed_after_signing() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let assertion = Assertion {
        flags: 0,
        ..Assertion::until(now(&svm) + VALIDITY)
    };
    let mut approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        0,
        &ix,
        &account.payer.pubkey(),
        assertion,
    );
    let mut message = approval.message.clone();
    message[32] = USER_PRESENT;
    approval.precompile = precompile_ix(
        &[Verified {
            key: &account.passkey.key(),
            signature: &account.passkey.sign(&approval.message),
            message: &message,
        }],
        u16::MAX,
    );

    assert_transaction_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        TransactionError::InstructionError(
            0,
            InstructionError::Custom(PrecompileError::InvalidSignature as u32),
        ),
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_client_data_changed_after_signing() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let client_data = String::from_utf8(approval.approval.client_data_json)
        .expect("client data is not UTF-8")
        .replace(ORIGIN, "https://other.example.com");
    approval.approval.client_data_json = client_data.into_bytes();

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyMessageMismatch,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_message_shorter_than_client_data_hash() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let message = &approval.message[approval.message.len() - 31..];
    approval.precompile = signed_precompile_ix(&account.passkey, message);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyMessageMismatch,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_registration_client_data() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let assertion = Assertion {
        kind: "webauthn.create",
        ..Assertion::until(now(&svm) + VALIDITY)
    };
    let approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        0,
        &ix,
        &account.payer.pubkey(),
        assertion,
    );

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyClientDataInvalid,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_non_device_passkey() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let stranger = Passkey::new("stranger passkey");
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval_with(
        &stranger,
        &account.address,
        0,
        &ix,
        &account.payer.pubkey(),
        Assertion::until(now(&svm) + VALIDITY),
    );

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::NotDevice,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_passkey_through_another_program() {
    let mut svm = setup_with_test_dex();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);
    let ix = forward_ix(with_passkeys(ix, vec![approval.approval]));

    assert_custody_error(
        send(&mut svm, &[approval.precompile, ix], &account.payer, &[]),
        CustodyError::PasskeyNotTopLevel,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn signer_approval_leaves_nonce() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let owner = account.owner.pubkey();
    let ix = withdraw_sol_ix(&owner, &account.address, &owner, AMOUNT);

    send(&mut svm, &[ix], &account.owner, &[]).expect("withdraw_sol failed");

    assert_eq!(nonce(&svm, &account.address), 0);
}

#[test]
fn runtime_refuses_forged_signature() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    approval.precompile.data[OFFSETS_START + OFFSETS_LEN] ^= 1;

    assert_transaction_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        TransactionError::InstructionError(
            0,
            InstructionError::Custom(PrecompileError::InvalidSignature as u32),
        ),
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn passkey_approves_withdraw_token() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let (mint, source) = deposit_tokens(&mut svm, &account.vault, AMOUNT);
    let destination = create_token_account(&mut svm, &account.payer, &mint, &Pubkey::new_unique());
    let ix = without_device(withdraw_token_ix(
        &account.owner.pubkey(),
        &account.address,
        &mint,
        &source,
        &destination,
        &TOKEN_PROGRAM_ID,
        AMOUNT,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &destination), AMOUNT);
    assert_eq!(token_balance(&svm, &source), 0);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn passkey_approves_issue_grant() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let grantee = Pubkey::new_unique();
    let params = IssueGrantParams {
        grantee,
        mint: None,
        per_call_cap: AMOUNT,
        cap: AMOUNT,
        period: 0,
        expires_at: now(&svm) + 3_600,
        recipients: vec![],
        programs: vec![],
    };
    let ix = without_device(issue_grant_ix(
        &account.owner.pubkey(),
        &account.payer.pubkey(),
        &account.address,
        0,
        params,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("issue_grant failed");

    let grant: Grant = fetch(&svm, &grant_pda(&account.address, 0).0);
    assert_eq!((grant.grantee, grant.cap), (grantee, AMOUNT));
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn passkey_approves_stake_sol() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    transfer_sol(&mut svm, &account.owner, &account.vault, STAKE);
    let vote = create_vote_account(&mut svm);
    let ix = without_device(stake_sol_ix(
        &account.owner.pubkey(),
        &account.address,
        0,
        &vote,
        STAKE,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("stake_sol failed");

    let rent = svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of());
    assert_eq!(balance(&svm, &stake_pda(&account.address, 0)), STAKE + rent);
    assert_eq!(balance(&svm, &account.vault), DEPOSIT - rent);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn passkey_approves_device_call() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let grant_vault = grant_vault_pda(&account.address, 0);
    transfer_sol(&mut svm, &account.owner, &grant_vault, AMOUNT);
    let destination = Pubkey::new_unique();
    let transfer =
        solana_system_interface::instruction::transfer(&grant_vault, &destination, AMOUNT);
    let ix = without_device(device_call_ix(
        &account.owner.pubkey(),
        &account.address,
        0,
        transfer,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);

    send_approved(&mut svm, &account.payer, ix, approval).expect("device_call failed");

    assert_eq!(balance(&svm, &destination), AMOUNT);
    assert_eq!(balance(&svm, &grant_vault), 0);
    assert_eq!(nonce(&svm, &account.address), 1);
}

#[test]
fn two_approved_instructions_use_consecutive_nonces() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = without_device(revoke_all_grants_ix(
        &account.owner.pubkey(),
        &account.address,
    ));
    let first = passkey_approval(&svm, &account, 0, &ix);
    let mut second = passkey_approval(&svm, &account, 1, &ix);
    second.approval.precompile_index = 2;
    let ixs = [
        first.precompile,
        with_passkeys(ix.clone(), vec![first.approval]),
        second.precompile,
        with_passkeys(ix, vec![second.approval]),
    ];

    send(&mut svm, &ixs, &account.payer, &[]).expect("revoke_all_grants failed");

    let stored: CustodyAccount = fetch(&svm, &account.address);
    assert_eq!((stored.generation, stored.nonce), (2, 2));
}

#[test]
fn refuses_same_approval_twice_in_one_transaction() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = without_device(revoke_all_grants_ix(
        &account.owner.pubkey(),
        &account.address,
    ));
    let approval = passkey_approval(&svm, &account, 0, &ix);
    let approved = with_passkeys(ix, vec![approval.approval]);
    let ixs = [approval.precompile, approved.clone(), approved];

    assert_custody_error(
        send(&mut svm, &ixs, &account.payer, &[]),
        CustodyError::PasskeyChallengeMismatch,
    );
    let stored: CustodyAccount = fetch(&svm, &account.address);
    assert_eq!((stored.generation, stored.nonce), (0, 0));
}

#[test]
fn accepts_precompile_after_instruction() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let ix = withdraw_ix(&account, &destination, AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    approval.approval.precompile_index = 1;
    let ixs = [
        with_passkeys(ix, vec![approval.approval]),
        approval.precompile,
    ];

    send(&mut svm, &ixs, &account.payer, &[]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &destination), AMOUNT);
}

#[test]
fn accepts_precompile_naming_itself_either_way() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);

    for (nonce, instruction_index) in [(0, u16::MAX), (1, 0)] {
        let destination = Pubkey::new_unique();
        let ix = withdraw_ix(&account, &destination, AMOUNT);
        let mut approval = passkey_approval(&svm, &account, nonce, &ix);
        approval.precompile = precompile_ix(
            &[Verified {
                key: &account.passkey.key(),
                signature: &account.passkey.sign(&approval.message),
                message: &approval.message,
            }],
            instruction_index,
        );

        send_approved(&mut svm, &account.payer, ix, approval).expect("withdraw_sol failed");

        assert_eq!(balance(&svm, &destination), AMOUNT);
    }
}

#[test]
fn refuses_more_approvals_than_allowed() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);
    let approvals = vec![approval.approval; MAX_PASSKEYS + 1];
    let ix = with_passkeys(ix, approvals);

    assert_custody_error(
        send(&mut svm, &[approval.precompile, ix], &account.payer, &[]),
        CustodyError::TooManyPasskeys,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_precompile_verifying_two_signatures() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let mut approval = passkey_approval(&svm, &account, 0, &ix);
    let verified = Verified {
        key: &account.passkey.key(),
        signature: &account.passkey.sign(&approval.message),
        message: &approval.message,
    };
    let other = Passkey::new("other passkey");
    let other_verified = Verified {
        key: &other.key(),
        signature: &other.sign(b"other message"),
        message: b"other message",
    };
    approval.precompile = precompile_ix(&[verified, other_verified], u16::MAX);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyPrecompileInvalid,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn refuses_approval_for_another_instruction_of_same_layout() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = without_device(revoke_all_grants_ix(
        &account.owner.pubkey(),
        &account.address,
    ));
    let signed = Instruction {
        data: instruction::CloseGrant { passkeys: vec![] }.data(),
        ..ix.clone()
    };
    let approval = passkey_approval(&svm, &account, 0, &signed);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyChallengeMismatch,
    );
    assert_eq!(
        fetch::<CustodyAccount>(&svm, &account.address).generation,
        0
    );
}

#[test]
fn refuses_expired_approval() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);
    warp_to(&mut svm, approval.approval.valid_until + 1);

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyExpired,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

#[test]
fn accepts_approval_at_validity_bounds() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);

    for (nonce, valid_until) in [(0, now(&svm) + MAX_APPROVAL_AGE), (1, now(&svm))] {
        let destination = Pubkey::new_unique();
        let ix = withdraw_ix(&account, &destination, AMOUNT);
        let assertion = Assertion::until(valid_until);
        let approval = passkey_approval_with(
            &account.passkey,
            &account.address,
            nonce,
            &ix,
            &account.payer.pubkey(),
            assertion,
        );

        send_approved(&mut svm, &account.payer, ix, approval).expect("withdraw_sol failed");

        assert_eq!(balance(&svm, &destination), AMOUNT);
    }
}

#[test]
fn refuses_approval_valid_for_too_long() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let ix = withdraw_ix(&account, &Pubkey::new_unique(), AMOUNT);
    let assertion = Assertion::until(now(&svm) + MAX_APPROVAL_AGE + 1);
    let approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        0,
        &ix,
        &account.payer.pubkey(),
        assertion,
    );

    assert_custody_error(
        send_approved(&mut svm, &account.payer, ix, approval),
        CustodyError::PasskeyValidityTooLong,
    );
    assert_eq!(balance(&svm, &account.vault), DEPOSIT);
}

/// Returns a legacy transaction of `ix`, built with no passkeys, approved
/// by the costliest quorum of [`MAX_THRESHOLD`] in a browser:
/// [`MAX_PASSKEYS`] passkeys with Chrome client data of [`ORIGIN`] and no
/// authenticator extensions, and Ed25519 signers in the device slots for
/// the rest, the first of them paying the fee, with no compute budget
/// instructions.
fn browser_quorum_transaction(
    ix: Instruction,
    account: &Pubkey,
    signers: &[Pubkey],
) -> Transaction {
    let ix = with_approvals(ix, &signers[1..].iter().collect::<Vec<_>>());
    let mut precompiles = Vec::new();
    let mut approvals = Vec::new();
    for index in 0..MAX_PASSKEYS {
        let passkey = Passkey::new(&format!("passkey {index}"));
        let assertion = Assertion {
            extra: CHROME_FIELD,
            ..Assertion::until(i64::MAX)
        };
        let mut approval = passkey_approval_with(&passkey, account, 0, &ix, &signers[0], assertion);
        approval.approval.precompile_index = u8::try_from(index).expect("too many passkeys");
        precompiles.push(approval.precompile);
        approvals.push(approval.approval);
    }
    let ixs = [precompiles, vec![with_passkeys(ix, approvals)]].concat();
    Transaction::new_with_payer(&ixs, Some(&signers[0]))
}

#[test]
fn browser_quorum_fits_legacy_transaction() {
    let account = Pubkey::new_unique();
    let signers: Vec<Pubkey> = (0..usize::from(MAX_THRESHOLD) - MAX_PASSKEYS)
        .map(|_| Pubkey::new_unique())
        .collect();
    let device = signers[0];
    let keys = |count: usize| (0..count).map(|_| Pubkey::new_unique()).collect();
    let mint = Pubkey::new_unique();
    let devices = ed25519_devices(&signers)
        .into_iter()
        .chain(
            (signers.len()..MAX_DEVICES)
                .map(|index| Passkey::new(&format!("device {index}")).device()),
        )
        .collect();
    let issue = |recipients, programs| IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: Some(mint),
        per_call_cap: u64::MAX,
        cap: u64::MAX,
        period: i64::MAX,
        expires_at: i64::MAX,
        recipients,
        programs,
    };
    let renew = |recipients, programs| RenewGrantParams {
        per_call_cap: u64::MAX,
        cap: u64::MAX,
        period: i64::MAX,
        expires_at: i64::MAX,
        recipients,
        programs,
    };
    let empty_call = Instruction {
        program_id: Pubkey::new_unique(),
        accounts: vec![],
        data: vec![],
    };
    let cases = [
        (
            "set_devices",
            set_devices_ix(&device, &account, devices, MAX_THRESHOLD),
        ),
        (
            "withdraw_sol",
            withdraw_sol_ix(&device, &account, &Pubkey::new_unique(), u64::MAX),
        ),
        (
            "withdraw_token",
            withdraw_token_ix(
                &device,
                &account,
                &mint,
                &Pubkey::new_unique(),
                &Pubkey::new_unique(),
                &TOKEN_2022_PROGRAM_ID,
                u64::MAX,
            ),
        ),
        (
            "issue_grant of a transfer grant",
            issue_grant_ix(
                &device,
                &device,
                &account,
                u64::MAX,
                issue(keys(MAX_RECIPIENTS), vec![]),
            ),
        ),
        (
            "issue_grant of a call grant",
            issue_grant_ix(
                &device,
                &device,
                &account,
                u64::MAX,
                issue(vec![], keys(MAX_PROGRAMS)),
            ),
        ),
        (
            "renew_grant of a transfer grant",
            renew_grant_ix(
                &device,
                &account,
                &Pubkey::new_unique(),
                renew(keys(MAX_RECIPIENTS), vec![]),
            ),
        ),
        (
            "renew_grant of a call grant",
            renew_grant_ix(
                &device,
                &account,
                &Pubkey::new_unique(),
                renew(vec![], keys(MAX_PROGRAMS)),
            ),
        ),
        (
            "fund_grant",
            fund_grant_ix(
                &device,
                &device,
                &account,
                u64::MAX,
                &mint,
                &TOKEN_2022_PROGRAM_ID,
                u64::MAX,
            ),
        ),
        (
            "device_call",
            device_call_ix(&device, &account, u64::MAX, empty_call),
        ),
        (
            "stake_sol",
            stake_sol_ix(&device, &account, u32::MAX, &Pubkey::new_unique(), u64::MAX),
        ),
        (
            "deactivate_stake",
            deactivate_stake_ix(&device, &account, u32::MAX),
        ),
        (
            "withdraw_stake",
            withdraw_stake_ix(&device, &account, u32::MAX, u64::MAX),
        ),
    ];

    let sizes: Vec<(&str, usize)> = cases
        .into_iter()
        .map(|(name, ix)| {
            let tx = browser_quorum_transaction(ix, &account, &signers);
            (name, transaction_size(&tx.into()))
        })
        .collect();

    assert_eq!(
        sizes,
        [
            ("set_devices", 1101),
            ("withdraw_sol", 933),
            ("withdraw_token", 999),
            ("issue_grant of a transfer grant", 1126),
            ("issue_grant of a call grant", 1126),
            ("renew_grant of a transfer grant", 1027),
            ("renew_grant of a call grant", 1027),
            ("fund_grant", 1132),
            ("device_call", 904),
            ("stake_sol", 1135),
            ("deactivate_stake", 962),
            ("withdraw_stake", 1003),
        ]
    );
    assert!(sizes.iter().all(|(_, size)| *size <= PACKET_DATA_SIZE));
}

#[test]
fn instructions_sysvar_resolves_lookup_table_accounts() {
    let mut svm = setup();
    let account = passkey_account(&mut svm, 1);
    let destination = Pubkey::new_unique();
    let ix = withdraw_ix(&account, &destination, AMOUNT);
    let approval = passkey_approval(&svm, &account, 0, &ix);
    let ixs = [
        approval.precompile,
        with_passkeys(ix, vec![approval.approval]),
    ];
    let tx = v0_transaction(&mut svm, &ixs, &account.payer, &[]);
    let VersionedMessage::V0(message) = &tx.message else {
        panic!("not a version 0 message");
    };
    for loaded in [
        account.address,
        account.vault,
        destination,
        INSTRUCTIONS_SYSVAR_ID,
    ] {
        assert!(
            !message.account_keys.contains(&loaded),
            "{loaded} is a static key"
        );
    }

    send_transaction(&mut svm, tx).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &destination), AMOUNT);
    assert_eq!(nonce(&svm, &account.address), 1);
}

/// Origin of the assertions of an Android app: its signing certificate's
/// base64url SHA-256 after `android:apk-key-hash:`, 64 characters in all.
const ANDROID_ORIGIN: &str = "android:apk-key-hash:PXfDv9wvcNQLaTRSuWADozmq22fHyDS8K1MsdwCBnWU";

/// Origin of a site whose assertions are made in a cross origin frame, 64
/// characters.
const FRAME_ORIGIN: &str = "https://passkey-approvals.wallet-frames.example-custody-svcs.com";

/// Origin of the page that embeds the frame, 64 characters.
const TOP_ORIGIN: &str = "https://embedding-merchant.checkout-pages.example-storefront.com";

/// Authenticator extension data of the worst case assertions.
const EXTENSIONS: [u8; 16] = [0xa5; 16];

/// Compute unit limit the worst case transactions set.
const COMPUTE_UNIT_LIMIT: u32 = 400_000;

/// Compute unit price, in micro lamports, the worst case transactions set.
const COMPUTE_UNIT_PRICE: u64 = 10_000;

/// Where a worst case assertion is made. A native app does not run in a
/// frame, so an app origin and a cross origin frame do not occur together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum WorstCase {
    /// An Android app, with [`ANDROID_ORIGIN`] and no frame.
    AndroidApp,
    /// A site in a cross origin frame, with [`FRAME_ORIGIN`] and
    /// [`TOP_ORIGIN`].
    CrossOriginFrame,
}

impl WorstCase {
    /// Returns the user present assertion of this case valid until
    /// `valid_until`, with Chrome's extra client data field and 16 bytes of
    /// authenticator extensions.
    fn assertion(self, valid_until: i64) -> Assertion<'static> {
        let (origin, top_origin) = match self {
            Self::AndroidApp => (ANDROID_ORIGIN, None),
            Self::CrossOriginFrame => (FRAME_ORIGIN, Some(TOP_ORIGIN)),
        };
        Assertion {
            flags: USER_PRESENT | EXTENSION_DATA,
            extensions: &EXTENSIONS,
            origin,
            top_origin,
            extra: CHROME_FIELD,
            ..Assertion::until(valid_until)
        }
    }
}

/// Who pays the fee of a worst case transaction.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FeePayer {
    /// The first Ed25519 device signer.
    Device,
    /// A relayer that is not a device and signs only for the fee.
    Relayer,
}

/// An account of two Ed25519 devices and a passkey, all three needed.
struct QuorumAccount {
    /// Owner, the first Ed25519 device.
    first: Keypair,
    /// The second Ed25519 device.
    second: Keypair,
    /// The passkey device.
    passkey: Passkey,
    /// Pays the fees of relayed transactions. Not a device.
    relayer: Keypair,
    /// Address of the account.
    address: Pubkey,
    /// Vault of the account.
    vault: Pubkey,
}

impl QuorumAccount {
    /// Returns the fee payer and the other signers of a transaction paid by
    /// `fee_payer`.
    fn signers(&self, fee_payer: FeePayer) -> (&Keypair, Vec<&Keypair>) {
        match fee_payer {
            FeePayer::Device => (&self.first, vec![&self.second]),
            FeePayer::Relayer => (&self.relayer, vec![&self.first, &self.second]),
        }
    }
}

/// Returns `count` devices: `first`, `second`, `passkey` and further
/// passkey devices.
fn quorum_devices(first: &Pubkey, second: &Pubkey, passkey: &Passkey, count: usize) -> Vec<Device> {
    [
        Device::Ed25519(*first),
        Device::Ed25519(*second),
        passkey.device(),
    ]
    .into_iter()
    .chain((3..count).map(|index| Passkey::new(&format!("device {index}")).device()))
    .collect()
}

/// Creates an account of two Ed25519 devices, a passkey and further
/// passkeys, `count` devices in all, with a threshold of [`MAX_THRESHOLD`]
/// and [`DEPOSIT`] lamports in its vault.
fn quorum_account(svm: &mut LiteSVM, count: usize) -> QuorumAccount {
    let first = funded_keypair(svm);
    let second = funded_keypair(svm);
    let passkey = Passkey::new("passkey");
    let devices = quorum_devices(&first.pubkey(), &second.pubkey(), &passkey, count);
    let address = create_account(svm, &first, devices, MAX_THRESHOLD);
    let vault = vault_pda(&address).0;
    transfer_sol(svm, &first, &vault, DEPOSIT);
    QuorumAccount {
        first,
        second,
        passkey,
        relayer: funded_keypair(svm),
        address,
        vault,
    }
}

/// Returns the instructions of a realistic worst case approval of `ix`,
/// built with the first device in its device slot and no passkeys, for a
/// transaction paid by `payer`.
///
/// They are the secp256r1 instruction, `ix` with the second device in its
/// second slot and one passkey approval with the assertion of `case`, and
/// a compute unit limit and a compute unit price, which a client can leave
/// out by dropping the last two.
fn worst_case_ixs(
    svm: &LiteSVM,
    account: &QuorumAccount,
    ix: Instruction,
    case: WorstCase,
    payer: &Pubkey,
) -> Vec<Instruction> {
    let ix = with_approvals(ix, &[&account.second.pubkey()]);
    let assertion = case.assertion(now(svm) + VALIDITY);
    let nonce = nonce(svm, &account.address);
    let approval = passkey_approval_with(
        &account.passkey,
        &account.address,
        nonce,
        &ix,
        payer,
        assertion,
    );
    vec![
        approval.precompile,
        with_passkeys(ix, vec![approval.approval]),
        ComputeBudgetInstruction::set_compute_unit_limit(COMPUTE_UNIT_LIMIT),
        ComputeBudgetInstruction::set_compute_unit_price(COMPUTE_UNIT_PRICE),
    ]
}

/// Sends the worst case approval of `ix` in `case` paid by `fee_payer` as a
/// version 0 transaction with a lookup table, and returns the sizes of the
/// same instructions as a legacy transaction and as that version 0
/// transaction.
///
/// LiteSVM accepts transactions larger than [`PACKET_DATA_SIZE`], so the
/// instructions run whatever their size, and the returned sizes show which
/// transactions a cluster would accept.
fn send_worst_case(
    svm: &mut LiteSVM,
    account: &QuorumAccount,
    ix: Instruction,
    case: WorstCase,
    fee_payer: FeePayer,
) -> (usize, usize) {
    let (payer, signers) = account.signers(fee_payer);
    let ixs = worst_case_ixs(svm, account, ix, case, &payer.pubkey());
    let legacy = Transaction::new_with_payer(&ixs, Some(&payer.pubkey()));
    let tx = v0_transaction(svm, &ixs, payer, &signers);
    let sizes = (transaction_size(&legacy.into()), transaction_size(&tx));
    svm.send_transaction(tx)
        .expect("worst case transaction failed");
    svm.expire_blockhash();
    sizes
}

#[test]
fn worst_case_quorum_runs_in_v0_transaction_with_lookup_table() {
    let mut svm = setup_with_test_hook();
    let account = quorum_account(&mut svm, 3);
    let (mint, source) =
        deposit_hooked_tokens(&mut svm, &account.vault, HookMode::Count, 8 * AMOUNT);
    let address = account.address;
    let first = account.first.pubkey();
    let vote = create_vote_account(&mut svm);
    let keys = |count: usize| (0..count).map(|_| Pubkey::new_unique()).collect();
    let mut sizes = Vec::new();

    let runs = [WorstCase::AndroidApp, WorstCase::CrossOriginFrame]
        .into_iter()
        .flat_map(|case| [(case, FeePayer::Device), (case, FeePayer::Relayer)]);

    for (run, (case, fee_payer)) in runs.enumerate() {
        let payer = account.signers(fee_payer).0.pubkey();
        let id = fetch::<CustodyAccount>(&svm, &address).next_grant_id;
        let grant_vault = grant_vault_pda(&address, id);
        transfer_sol(&mut svm, &account.relayer, &grant_vault, AMOUNT);
        let index = u32::try_from(run).expect("too many runs");
        let funder = funded_keypair(&mut svm);
        transfer_sol(&mut svm, &funder, &account.vault, STAKE);
        let destination = create_ata(&mut svm, &account.relayer, &mint, &Pubkey::new_unique());
        let devices = quorum_devices(
            &first,
            &account.second.pubkey(),
            &account.passkey,
            MAX_DEVICES,
        );
        let expires_at = now(&svm) + 3_600;
        let issue = |recipients, programs| IssueGrantParams {
            grantee: Pubkey::new_unique(),
            mint: Some(mint),
            per_call_cap: AMOUNT,
            cap: AMOUNT,
            period: 0,
            expires_at,
            recipients,
            programs,
        };
        let renew = |recipients, programs| RenewGrantParams {
            per_call_cap: AMOUNT,
            cap: AMOUNT,
            period: 0,
            expires_at,
            recipients,
            programs,
        };
        let call = solana_system_interface::instruction::transfer(
            &grant_vault,
            &Pubkey::new_unique(),
            AMOUNT,
        );
        let cases = [
            (
                "set_devices",
                set_devices_ix(&first, &address, devices, MAX_THRESHOLD),
            ),
            (
                "withdraw_sol",
                withdraw_sol_ix(&first, &address, &Pubkey::new_unique(), AMOUNT),
            ),
            (
                "withdraw_token",
                with_hook_accounts(
                    withdraw_token_ix(
                        &first,
                        &address,
                        &mint,
                        &source,
                        &destination,
                        &TOKEN_2022_PROGRAM_ID,
                        AMOUNT,
                    ),
                    &mint,
                ),
            ),
            (
                "issue_grant of a transfer grant",
                issue_grant_ix(
                    &first,
                    &payer,
                    &address,
                    id,
                    issue(keys(MAX_RECIPIENTS), vec![]),
                ),
            ),
            (
                "issue_grant of a call grant",
                issue_grant_ix(
                    &first,
                    &payer,
                    &address,
                    id + 1,
                    issue(vec![], keys(MAX_PROGRAMS)),
                ),
            ),
            (
                "renew_grant of a transfer grant",
                renew_grant_ix(
                    &first,
                    &address,
                    &grant_pda(&address, id).0,
                    renew(keys(MAX_RECIPIENTS), vec![]),
                ),
            ),
            (
                "renew_grant of a call grant",
                renew_grant_ix(
                    &first,
                    &address,
                    &grant_pda(&address, id + 1).0,
                    renew(vec![], keys(MAX_PROGRAMS)),
                ),
            ),
            (
                "fund_grant",
                with_hook_accounts(
                    fund_grant_ix(
                        &first,
                        &payer,
                        &address,
                        id + 1,
                        &mint,
                        &TOKEN_2022_PROGRAM_ID,
                        AMOUNT,
                    ),
                    &mint,
                ),
            ),
            ("device_call", device_call_ix(&first, &address, id, call)),
            (
                "stake_sol",
                stake_sol_ix(&first, &address, index, &vote, STAKE),
            ),
            (
                "deactivate_stake",
                deactivate_stake_ix(&first, &address, index),
            ),
            (
                "withdraw_stake",
                withdraw_stake_ix(&first, &address, index, STAKE),
            ),
        ];

        for (name, ix) in cases {
            let (legacy, v0) = send_worst_case(&mut svm, &account, ix, case, fee_payer);
            sizes.push((name, case, fee_payer, legacy, v0));
            next_epoch(&mut svm);
        }
    }

    assert_eq!(
        sizes,
        [
            (
                "set_devices",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1207,
                1181
            ),
            (
                "withdraw_sol",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1039,
                920
            ),
            (
                "withdraw_token",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1204,
                930
            ),
            (
                "issue_grant of a transfer grant",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1232,
                1144
            ),
            (
                "issue_grant of a call grant",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1232,
                1144
            ),
            (
                "renew_grant of a transfer grant",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1133,
                1076
            ),
            (
                "renew_grant of a call grant",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1133,
                1076
            ),
            (
                "fund_grant",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1337,
                939
            ),
            (
                "device_call",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1056,
                937
            ),
            (
                "stake_sol",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1241,
                936
            ),
            (
                "deactivate_stake",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1068,
                918
            ),
            (
                "withdraw_stake",
                WorstCase::AndroidApp,
                FeePayer::Device,
                1109,
                928
            ),
            (
                "set_devices",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1303,
                1277
            ),
            (
                "withdraw_sol",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1135,
                1016
            ),
            (
                "withdraw_token",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1300,
                1026
            ),
            (
                "issue_grant of a transfer grant",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1328,
                1240
            ),
            (
                "issue_grant of a call grant",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1328,
                1240
            ),
            (
                "renew_grant of a transfer grant",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1229,
                1172
            ),
            (
                "renew_grant of a call grant",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1229,
                1172
            ),
            (
                "fund_grant",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1433,
                1035
            ),
            (
                "device_call",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1152,
                1033
            ),
            (
                "stake_sol",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1337,
                1032
            ),
            (
                "deactivate_stake",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1164,
                1014
            ),
            (
                "withdraw_stake",
                WorstCase::AndroidApp,
                FeePayer::Relayer,
                1205,
                1024
            ),
            (
                "set_devices",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1285,
                1259
            ),
            (
                "withdraw_sol",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1117,
                998
            ),
            (
                "withdraw_token",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1282,
                1008
            ),
            (
                "issue_grant of a transfer grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1310,
                1222
            ),
            (
                "issue_grant of a call grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1310,
                1222
            ),
            (
                "renew_grant of a transfer grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1211,
                1154
            ),
            (
                "renew_grant of a call grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1211,
                1154
            ),
            (
                "fund_grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1415,
                1017
            ),
            (
                "device_call",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1134,
                1015
            ),
            (
                "stake_sol",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1319,
                1014
            ),
            (
                "deactivate_stake",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1146,
                996
            ),
            (
                "withdraw_stake",
                WorstCase::CrossOriginFrame,
                FeePayer::Device,
                1187,
                1006
            ),
            (
                "set_devices",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1381,
                1355
            ),
            (
                "withdraw_sol",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1213,
                1094
            ),
            (
                "withdraw_token",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1378,
                1104
            ),
            (
                "issue_grant of a transfer grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1406,
                1318
            ),
            (
                "issue_grant of a call grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1406,
                1318
            ),
            (
                "renew_grant of a transfer grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1307,
                1250
            ),
            (
                "renew_grant of a call grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1307,
                1250
            ),
            (
                "fund_grant",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1511,
                1113
            ),
            (
                "device_call",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1230,
                1111
            ),
            (
                "stake_sol",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1415,
                1110
            ),
            (
                "deactivate_stake",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1242,
                1092
            ),
            (
                "withdraw_stake",
                WorstCase::CrossOriginFrame,
                FeePayer::Relayer,
                1283,
                1102
            ),
        ]
    );
    assert_eq!(hook_counter(&svm, &mint).transfers, 8);
}

/// Sends `set_devices` of the first `keep` devices and `threshold` on a
/// new account of [`MAX_DEVICES`] devices and [`MAX_THRESHOLD`], approved
/// by its costliest quorum with the assertion of `case` and paid by
/// `fee_payer`, as a version 0 transaction with a lookup table that must
/// fit [`PACKET_DATA_SIZE`]. Leaves out the compute budget instructions
/// unless `compute_budget`. Returns the size of the transaction and the
/// account after it.
fn shrink_maximal_account(
    svm: &mut LiteSVM,
    case: WorstCase,
    fee_payer: FeePayer,
    compute_budget: bool,
    keep: usize,
    threshold: u8,
) -> (usize, CustodyAccount) {
    let account = quorum_account(svm, MAX_DEVICES);
    let devices = fetch::<CustodyAccount>(svm, &account.address).devices[..keep].to_vec();
    let ix = set_devices_ix(
        &account.first.pubkey(),
        &account.address,
        devices,
        threshold,
    );
    let (payer, signers) = account.signers(fee_payer);
    let mut ixs = worst_case_ixs(svm, &account, ix, case, &payer.pubkey());
    if !compute_budget {
        ixs.truncate(2);
    }
    let tx = v0_transaction(svm, &ixs, payer, &signers);
    let size = transaction_size(&tx);
    send_transaction(svm, tx).expect("set_devices failed");
    (size, fetch(svm, &account.address))
}

#[test]
fn quorum_lowers_threshold_or_shrinks_maximal_device_list_in_one_transaction() {
    let mut svm = setup();
    let mut sizes = Vec::new();

    for case in [WorstCase::AndroidApp, WorstCase::CrossOriginFrame] {
        let (lowered_size, lowered) =
            shrink_maximal_account(&mut svm, case, FeePayer::Device, false, MAX_DEVICES, 1);
        let (shrunk_size, shrunk) =
            shrink_maximal_account(&mut svm, case, FeePayer::Relayer, true, 4, MAX_THRESHOLD);

        assert_eq!((lowered.devices.len(), lowered.threshold), (MAX_DEVICES, 1));
        assert_eq!((shrunk.devices.len(), shrunk.threshold), (4, MAX_THRESHOLD));
        sizes.push((case, lowered_size, shrunk_size));
    }

    assert_eq!(
        sizes,
        [
            (WorstCase::AndroidApp, 1129, 1141),
            (WorstCase::CrossOriginFrame, 1207, 1219),
        ]
    );
}

/// Returns `bytes` as lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Unix timestamp of the cluster clock in the client vector.
const VECTOR_TIME: i64 = 1_700_000_000;

#[test]
fn withdraw_sol_approval_matches_client_vector() {
    let mut svm = setup();
    warp_to(&mut svm, VECTOR_TIME);
    let owner = Keypair::new_from_array([1; 32]);
    svm.airdrop(&owner.pubkey(), FUNDED_LAMPORTS)
        .expect("airdrop failed");
    let passkey = Passkey::new("passkey");
    let devices = vec![Device::Ed25519(owner.pubkey()), passkey.device()];
    let address = create_account(&mut svm, &owner, devices, 1);
    transfer_sol(&mut svm, &owner, &vault_pda(&address).0, DEPOSIT);
    let payer = funded_keypair(&mut svm);
    let destination = Pubkey::new_from_array([4; 32]);
    let ix = without_device(withdraw_sol_ix(
        &owner.pubkey(),
        &address,
        &destination,
        AMOUNT,
    ));
    let assertion = Assertion::until(VECTOR_TIME + VALIDITY);
    let approval = passkey_approval_with(&passkey, &address, 0, &ix, &payer.pubkey(), assertion);
    let accounts: Vec<(String, u8)> = ix
        .accounts
        .iter()
        .map(|meta| {
            (
                meta.pubkey.to_string(),
                account_flags(&ix, &payer.pubkey(), &meta.pubkey),
            )
        })
        .collect();

    assert_eq!(
        hex(&passkey.key()),
        "0245fad80a02a34e942bd7ee77715d42a6de633a916747f7f076e577a2109792e0"
    );
    assert_eq!(
        address.to_string(),
        "HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr"
    );
    assert_eq!(
        accounts,
        [
            ("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH".to_owned(), 0),
            ("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH".to_owned(), 0),
            ("CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH".to_owned(), 0),
            ("HrBsT8Q4bub8jFBVccc4PLCCLDzKcBnUrc6Kw139WoRr".to_owned(), 2),
            ("AwnL83MbKYfA23LHEXTfWoHLsZ1HJsMHr2Mcgwg4hbV7".to_owned(), 2),
            ("GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq".to_owned(), 2),
            ("11111111111111111111111111111111".to_owned(), 0),
            ("Sysvar1nstructions1111111111111111111111111".to_owned(), 0),
        ]
    );
    assert_eq!(
        hex(&ix.data[..ix.data.len() - NO_PASSKEYS_LEN]),
        "91834a8841892a268096980000000000"
    );
    assert_eq!(
        hex(&approval.message[..37]),
        "eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c0100000001"
    );
    assert_eq!(
        String::from_utf8_lossy(&approval.approval.client_data_json),
        r#"{"type":"webauthn.get","challenge":"jYC4ulVuNrr67mr1lUuWwc3ssd0oCzJBwYN5QGnDT-c","origin":"https://wallet.example.com","crossOrigin":false}"#
    );
    assert_eq!(
        hex(&approval.message),
        "eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c01000000013175013a6aa4db95428fb8ee1caa9f159ca6e4dcaacbae439faf5ed9ed77ab70"
    );

    let ix = with_passkeys(ix, vec![approval.approval]);
    assert_eq!(hex(&ix.data), "91834a8841892a268096980000000000010000008b0000007b2274797065223a22776562617574686e2e676574222c226368616c6c656e6765223a226a594334756c56754e727236376d72316c557557776333737364306f437a4a4277594e3551476e44542d63222c226f726967696e223a2268747470733a2f2f77616c6c65742e6578616d706c652e636f6d222c2263726f73734f726967696e223a66616c73657d0078f1536500000000");
    assert_eq!(
        hex(&approval.precompile.data),
        "01001000ffff5000ffff71004500ffff39e294d66560250721e568b8036f0de9383f5b6d5e095f7c97b963b00a5112aa0093c6731cea2061fc91b6767dfe7feeae3123b07a1f6c2275d7626a5e4204b50245fad80a02a34e942bd7ee77715d42a6de633a916747f7f076e577a2109792e0eca1ab56a47b16311220e4d86e60348b492f7cb46895290e176e70359742e41c01000000013175013a6aa4db95428fb8ee1caa9f159ca6e4dcaacbae439faf5ed9ed77ab70"
    );

    send(&mut svm, &[approval.precompile, ix], &payer, &[]).expect("withdraw_sol failed");
    assert_eq!(balance(&svm, &destination), AMOUNT);
}
