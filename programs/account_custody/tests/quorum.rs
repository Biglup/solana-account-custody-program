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

//! Tests for accounts that need several devices to approve.
//!
//! An account of three devices with a threshold of two refuses each
//! sensitive instruction signed by one device and accepts it signed by two,
//! while one device still closes grants, revokes every grant and sweeps a
//! grant vault.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{
    CustodyAccount, CustodyError, Device, Grant, IssueGrantParams, RenewGrantParams, MAX_DEVICES,
    MAX_THRESHOLD, PASSKEY_KEY_LEN,
};
use anchor_lang::{
    error::ErrorCode,
    prelude::Pubkey,
    solana_program::instruction::{AccountMeta, Instruction},
};
use anchor_spl::associated_token::get_associated_token_address;
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use solana_keypair::Keypair;
use solana_signer::Signer;
use test_dex::ID as TEST_DEX_ID;

/// Lamports or tokens deposited to the vault.
const DEPOSIT: u64 = 1_000_000_000;

/// Lamports or tokens moved by each instruction under test.
const AMOUNT: u64 = 1_000;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

/// An account of three devices.
struct Quorum {
    /// The devices, the owner first.
    devices: [Keypair; 3],
    /// Address of the account.
    address: Pubkey,
    /// Vault of the account.
    vault: Pubkey,
}

impl Quorum {
    /// Returns the devices as Ed25519 devices.
    fn keys(&self) -> Vec<Device> {
        self.devices
            .iter()
            .map(|device| Device::Ed25519(device.pubkey()))
            .collect()
    }
}

/// Creates an account of three devices needing `threshold` of them, with
/// [`DEPOSIT`] lamports in its vault.
fn quorum(svm: &mut LiteSVM, threshold: u8) -> Quorum {
    let devices = [
        funded_keypair(svm),
        funded_keypair(svm),
        funded_keypair(svm),
    ];
    let keys = devices
        .iter()
        .map(|device| Device::Ed25519(device.pubkey()))
        .collect();
    let address = create_account(svm, &devices[0], keys, threshold);
    let vault = vault_pda(&address).0;
    let depositor = funded_keypair(svm);
    transfer_sol(svm, &depositor, &vault, DEPOSIT);
    Quorum {
        devices,
        address,
        vault,
    }
}

/// Sends `ix` signed by the first device alone.
fn send_by_one(svm: &mut LiteSVM, quorum: &Quorum, ix: Instruction) -> TransactionResult {
    send(svm, &[ix], &quorum.devices[0], &[])
}

/// Sends `ix` signed by the first device and approved by the second.
fn send_by_two(svm: &mut LiteSVM, quorum: &Quorum, ix: Instruction) -> TransactionResult {
    let ix = with_approvals(ix, &[&quorum.devices[1].pubkey()]);
    send(svm, &[ix], &quorum.devices[0], &[&quorum.devices[1]])
}

/// Terms of a call grant of `mint` listing the test exchange.
fn call_params(svm: &LiteSVM, mint: &Pubkey) -> IssueGrantParams {
    IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: Some(*mint),
        per_call_cap: AMOUNT,
        cap: AMOUNT,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    }
}

/// Builds an `issue_grant` of grant `id` with `params`, signed and paid by
/// the first device.
fn issue_ix(quorum: &Quorum, id: u64, params: IssueGrantParams) -> Instruction {
    let device = quorum.devices[0].pubkey();
    issue_grant_ix(&device, &device, &quorum.address, id, params)
}

/// Deposits [`DEPOSIT`] tokens of a new mint to the vault and issues call
/// grant 0 for it, approved by two devices.
///
/// Returns the mint.
fn call_grant(svm: &mut LiteSVM, quorum: &Quorum) -> Pubkey {
    let (mint, _) = deposit_tokens(svm, &quorum.vault, DEPOSIT);
    let params = call_params(svm, &mint);
    send_by_two(svm, quorum, issue_ix(quorum, 0, params)).expect("issue_grant failed");
    mint
}

/// Builds a `fund_grant` of [`AMOUNT`] tokens of `mint` for grant 0, signed
/// and paid by the first device.
fn fund_ix(quorum: &Quorum, mint: &Pubkey) -> Instruction {
    let device = quorum.devices[0].pubkey();
    fund_grant_ix(
        &device,
        &device,
        &quorum.address,
        0,
        mint,
        &TOKEN_PROGRAM_ID,
        AMOUNT,
    )
}

#[test]
fn creates_account_with_threshold() {
    let mut svm = setup();

    let quorum = quorum(&mut svm, 2);

    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.devices, quorum.keys());
    assert_eq!(account.threshold, 2);
}

#[test]
fn withdraw_sol_needs_two_of_three_devices() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let destination = Pubkey::new_unique();
    let ix = withdraw_sol_ix(
        &quorum.devices[0].pubkey(),
        &quorum.address,
        &destination,
        DEPOSIT,
    );

    assert_custody_error(
        send_by_one(&mut svm, &quorum, ix.clone()),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT);

    send_by_two(&mut svm, &quorum, ix).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &quorum.vault), 0);
    assert_eq!(balance(&svm, &destination), DEPOSIT);
}

#[test]
fn any_two_devices_approve() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let [_, second, third] = &quorum.devices;
    let ix = withdraw_sol_ix(&third.pubkey(), &quorum.address, &third.pubkey(), AMOUNT);
    let ix = with_approvals(ix, &[&second.pubkey()]);

    send(&mut svm, &[ix], third, &[second]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT - AMOUNT);
}

#[test]
fn third_device_slot_counts() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 3);
    let [first, second, third] = &quorum.devices;
    let ix = withdraw_sol_ix(&first.pubkey(), &quorum.address, &first.pubkey(), AMOUNT);
    let two = with_approvals(ix.clone(), &[&second.pubkey()]);
    let three = with_approvals(ix, &[&second.pubkey(), &third.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[two], first, &[second]),
        CustodyError::NotEnoughApprovals,
    );
    send(&mut svm, &[three], first, &[second, third]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT - AMOUNT);
}

#[test]
fn duplicate_signer_counted_once() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = &quorum.devices[0];
    let ix = withdraw_sol_ix(&device.pubkey(), &quorum.address, &device.pubkey(), AMOUNT);
    let ix = with_approvals(ix, &[&device.pubkey(), &device.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[ix], device, &[]),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT);
}

#[test]
fn non_device_signer_not_counted() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = &quorum.devices[0];
    let stranger = funded_keypair(&mut svm);
    let ix = withdraw_sol_ix(
        &device.pubkey(),
        &quorum.address,
        &stranger.pubkey(),
        AMOUNT,
    );
    let ix = with_approvals(ix, &[&stranger.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[ix], device, &[&stranger]),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT);
}

#[test]
fn stranger_in_device_slot_not_counted() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 3);
    let stranger = funded_keypair(&mut svm);
    let [_, second, third] = &quorum.devices;
    let ix = withdraw_sol_ix(
        &stranger.pubkey(),
        &quorum.address,
        &stranger.pubkey(),
        AMOUNT,
    );
    let ix = with_approvals(ix, &[&second.pubkey(), &third.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[second, third]),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT);
}

#[test]
fn strangers_alone_give_no_approval() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 1);
    let stranger = funded_keypair(&mut svm);
    let other = funded_keypair(&mut svm);
    let ix = withdraw_sol_ix(
        &stranger.pubkey(),
        &quorum.address,
        &stranger.pubkey(),
        AMOUNT,
    );
    let ix = with_approvals(ix, &[&other.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[&other]),
        CustodyError::NotDevice,
    );
    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT);
}

#[test]
fn approving_devices_act_without_device_slot() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let payer = funded_keypair(&mut svm);
    let [_, second, third] = &quorum.devices;
    let mut ix = withdraw_sol_ix(&second.pubkey(), &quorum.address, &second.pubkey(), AMOUNT);
    ix.accounts[0] = AccountMeta::new_readonly(account_custody::ID, false);
    let ix = with_approvals(ix, &[&second.pubkey(), &third.pubkey()]);

    send(&mut svm, &[ix], &payer, &[second, third]).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT - AMOUNT);
}

#[test]
fn withdraw_token_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &quorum.vault, DEPOSIT);
    let destination = create_ata(&mut svm, &quorum.devices[0], &mint, &Pubkey::new_unique());
    let ix = withdraw_token_ix(
        &quorum.devices[0].pubkey(),
        &quorum.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        AMOUNT,
    );

    assert_custody_error(
        send_by_one(&mut svm, &quorum, ix.clone()),
        CustodyError::NotEnoughApprovals,
    );
    send_by_two(&mut svm, &quorum, ix).expect("withdraw_token failed");

    assert_eq!(token_balance(&svm, &destination), AMOUNT);
}

#[test]
fn set_devices_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = quorum.devices[0].pubkey();
    let ix = set_devices_ix(&device, &quorum.address, ed25519_devices(&[device]), 1);

    assert_custody_error(
        send_by_one(&mut svm, &quorum, ix.clone()),
        CustodyError::NotEnoughApprovals,
    );
    send_by_two(&mut svm, &quorum, ix).expect("set_devices failed");

    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.devices, ed25519_devices(&[device]));
    assert_eq!(account.threshold, 1);
}

#[test]
fn set_devices_refuses_approval_by_new_device() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = &quorum.devices[0];
    let newcomer = funded_keypair(&mut svm);
    let ix = set_devices_ix(
        &device.pubkey(),
        &quorum.address,
        ed25519_devices(&[device.pubkey(), newcomer.pubkey()]),
        1,
    );
    let ix = with_approvals(ix, &[&newcomer.pubkey()]);

    assert_custody_error(
        send(&mut svm, &[ix], device, &[&newcomer]),
        CustodyError::NotEnoughApprovals,
    );
    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.devices, quorum.keys());
    assert_eq!(account.threshold, 2);
}

#[test]
fn set_devices_refuses_approval_slot_without_signature() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = &quorum.devices[0];
    let mut ix = set_devices_ix(
        &device.pubkey(),
        &quorum.address,
        ed25519_devices(&[device.pubkey()]),
        1,
    );
    ix.accounts[1] = AccountMeta::new_readonly(quorum.devices[1].pubkey(), false);

    assert_anchor_error(
        send(&mut svm, &[ix], device, &[]),
        ErrorCode::AccountNotSigner,
    );
    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.devices, quorum.keys());
    assert_eq!(account.threshold, 2);
}

#[test]
fn lowered_threshold_lets_one_device_act() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = quorum.devices[0].pubkey();
    let ix = set_devices_ix(&device, &quorum.address, quorum.keys(), 1);
    send_by_two(&mut svm, &quorum, ix).expect("set_devices failed");
    let ix = withdraw_sol_ix(&device, &quorum.address, &device, AMOUNT);

    send_by_one(&mut svm, &quorum, ix).expect("withdraw_sol failed");

    assert_eq!(balance(&svm, &quorum.vault), DEPOSIT - AMOUNT);
}

#[test]
fn issue_grant_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let params = call_params(&svm, &Pubkey::new_unique());

    assert_custody_error(
        send_by_one(&mut svm, &quorum, issue_ix(&quorum, 0, params.clone())),
        CustodyError::NotEnoughApprovals,
    );
    assert!(svm.get_account(&grant_pda(&quorum.address, 0).0).is_none());
    send_by_two(&mut svm, &quorum, issue_ix(&quorum, 0, params)).expect("issue_grant failed");

    let grant: Grant = fetch(&svm, &grant_pda(&quorum.address, 0).0);
    assert_eq!(grant.programs, vec![TEST_DEX_ID]);
}

#[test]
fn renew_grant_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    call_grant(&mut svm, &quorum);
    let grant = grant_pda(&quorum.address, 0).0;
    let params = RenewGrantParams {
        per_call_cap: AMOUNT,
        cap: 2 * AMOUNT,
        period: 0,
        expires_at: now(&svm) + 2 * LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    };
    let ix = renew_grant_ix(&quorum.devices[0].pubkey(), &quorum.address, &grant, params);

    assert_custody_error(
        send_by_one(&mut svm, &quorum, ix.clone()),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(fetch::<Grant>(&svm, &grant).cap, AMOUNT);
    send_by_two(&mut svm, &quorum, ix).expect("renew_grant failed");

    assert_eq!(fetch::<Grant>(&svm, &grant).cap, 2 * AMOUNT);
}

#[test]
fn fund_grant_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let mint = call_grant(&mut svm, &quorum);
    let grant_vault_ata = get_associated_token_address(&grant_vault_pda(&quorum.address, 0), &mint);

    assert_custody_error(
        send_by_one(&mut svm, &quorum, fund_ix(&quorum, &mint)),
        CustodyError::NotEnoughApprovals,
    );
    assert!(svm.get_account(&grant_vault_ata).is_none());
    send_by_two(&mut svm, &quorum, fund_ix(&quorum, &mint)).expect("fund_grant failed");

    assert_eq!(token_balance(&svm, &grant_vault_ata), AMOUNT);
}

#[test]
fn device_call_needs_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let grant_vault = grant_vault_pda(&quorum.address, 0);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &grant_vault, DEPOSIT);
    let destination = Pubkey::new_unique();
    let inner = solana_system_interface::instruction::transfer(&grant_vault, &destination, DEPOSIT);
    let ix = device_call_ix(&quorum.devices[0].pubkey(), &quorum.address, 0, inner);

    assert_custody_error(
        send_by_one(&mut svm, &quorum, ix.clone()),
        CustodyError::NotEnoughApprovals,
    );
    assert_eq!(balance(&svm, &grant_vault), DEPOSIT);
    send_by_two(&mut svm, &quorum, ix).expect("device_call failed");

    assert_eq!(balance(&svm, &destination), DEPOSIT);
}

#[test]
fn one_device_closes_grant_under_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    call_grant(&mut svm, &quorum);
    let grant = grant_pda(&quorum.address, 0).0;
    let ix = close_grant_ix(&quorum.devices[2].pubkey(), &quorum.address, &grant);

    send(&mut svm, &[ix], &quorum.devices[2], &[]).expect("close_grant failed");

    assert!(svm.get_account(&grant).is_none());
}

#[test]
fn one_device_revokes_all_grants_under_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 3);
    let ix = revoke_all_grants_ix(&quorum.devices[1].pubkey(), &quorum.address);

    send(&mut svm, &[ix], &quorum.devices[1], &[]).expect("revoke_all_grants failed");

    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.generation, 1);
}

#[test]
fn one_device_sweeps_grant_vault_under_threshold() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let mint = call_grant(&mut svm, &quorum);
    send_by_two(&mut svm, &quorum, fund_ix(&quorum, &mint)).expect("fund_grant failed");
    let vault_ata = get_associated_token_address(&quorum.vault, &mint);
    let source = get_associated_token_address(&grant_vault_pda(&quorum.address, 0), &mint);
    let ix = sweep_grant_vault_ix(
        &quorum.devices[2].pubkey(),
        &quorum.address,
        0,
        &mint,
        &source,
        &TOKEN_PROGRAM_ID,
    );

    send(&mut svm, &[ix], &quorum.devices[2], &[]).expect("sweep_grant_vault failed");

    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
    assert!(svm.get_account(&source).is_none());
}

/// Returns the owner as an Ed25519 device followed by `signers` more
/// Ed25519 devices and `passkeys` passkey devices.
fn mixed_devices(owner: &Pubkey, signers: usize, passkeys: u8) -> Vec<Device> {
    let mut devices = ed25519_devices(&[*owner]);
    devices.extend((0..signers).map(|_| Device::Ed25519(Pubkey::new_unique())));
    devices.extend((0..passkeys).map(|index| Device::Secp256r1([index; PASSKEY_KEY_LEN])));
    devices
}

#[test]
fn rejects_threshold_out_of_bounds_at_creation() {
    let mut svm = setup();
    let owner = funded_keypair(&mut svm);
    let key = owner.pubkey();

    for (devices, threshold) in [
        (mixed_devices(&key, 0, 0), 0),
        (mixed_devices(&key, 1, 0), 3),
        (mixed_devices(&key, MAX_DEVICES - 1, 0), MAX_THRESHOLD + 1),
        (mixed_devices(&key, 2, 2), MAX_THRESHOLD + 1),
        (mixed_devices(&key, 0, 7), 3),
    ] {
        let ix = create_account_ix(&key, &key, devices, threshold);

        assert_custody_error(
            send(&mut svm, &[ix], &owner, &[]),
            CustodyError::InvalidThreshold,
        );
    }
    assert!(svm.get_account(&account_pda(&owner.pubkey()).0).is_none());
}

#[test]
fn accepts_threshold_bounds_at_creation() {
    let mut svm = setup();

    for (signers, passkeys, threshold) in [
        (0, 0, 1),
        (2, 0, 3),
        (MAX_DEVICES - 1, 0, 3),
        (1, 2, MAX_THRESHOLD),
        (0, 7, 2),
    ] {
        let owner = funded_keypair(&mut svm);
        let devices = mixed_devices(&owner.pubkey(), signers, passkeys);

        let address = create_account(&mut svm, &owner, devices, threshold);

        assert_eq!(fetch::<CustodyAccount>(&svm, &address).threshold, threshold);
    }
}

#[test]
fn rejects_threshold_out_of_bounds_on_set_devices() {
    let mut svm = setup();
    let quorum = quorum(&mut svm, 2);
    let device = quorum.devices[0].pubkey();

    for (devices, threshold) in [(quorum.keys(), 0), (ed25519_devices(&[device]), 2)] {
        let ix = set_devices_ix(&device, &quorum.address, devices, threshold);

        assert_custody_error(
            send_by_two(&mut svm, &quorum, ix),
            CustodyError::InvalidThreshold,
        );
    }
    let account: CustodyAccount = fetch(&svm, &quorum.address);
    assert_eq!(account.devices, quorum.keys());
    assert_eq!(account.threshold, 2);
}
